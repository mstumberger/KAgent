//! Hardware/driver tools (tools.md section 6): hardware, power, audio, bluetooth,
//! crashes, drivers, disk_health (PRIV part stubbed until S8).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::exec::exec;
use super::{parse, read_trim};
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};

mod crashes;
mod disk_health;
mod power;
pub use crashes::Crashes;
pub use disk_health::{summarize_smart, DiskHealth};
pub use power::Power;

fn ro_contract(name: &str, description: &str, schema: Value) -> ToolContract {
    ToolContract::read_only(name, description, schema).timeout(30_000, 60_000)
}

async fn run(ctx: &ToolContext, argv: Vec<String>) -> String {
    match exec(ctx, &argv).run().await {
        Ok(r) => r.render(),
        Err(e) => format!("unavailable: {e}\n"),
    }
}

// ---------------------------------------------------------------- hardware

pub struct Hardware {
    contract: ToolContract,
}

impl Hardware {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "hardware",
                "Hardware inventory: PCI devices with drivers (lspci), USB devices, sensor temperatures, GPU status (nvidia-smi).",
                json!({"type":"object","properties":{
                    "section":{"type":"string","enum":["pci","usb","sensors","gpu"]}
                }}),
            ),
        }
    }
}

impl Default for Hardware {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct SectionArgs {
    section: Option<String>,
}

#[async_trait]
impl Tool for Hardware {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: SectionArgs = parse(input)?;
        let want = args.section.as_deref();
        let mut out = String::new();
        if want.is_none() || matches!(want, Some("pci")) {
            out.push_str("## pci\n");
            out.push_str(&run(&ctx, vec!["lspci".into(), "-nnk".into()]).await);
            out.push('\n');
        }
        if want.is_none() || matches!(want, Some("usb")) {
            out.push_str("\n## usb\n");
            out.push_str(&run(&ctx, vec!["lsusb".into()]).await);
            out.push('\n');
        }
        if want.is_none() || matches!(want, Some("sensors")) {
            out.push_str("\n## sensors\n");
            out.push_str(&run(&ctx, vec!["sensors".into(), "-j".into()]).await);
            out.push('\n');
        }
        if want.is_none() || matches!(want, Some("gpu")) {
            out.push_str("\n## gpu\n");
            if super::exec::which("nvidia-smi") {
                out.push_str(&run(
                    &ctx,
                    vec![
                        "nvidia-smi".into(),
                        "--query-gpu=name,driver_version,temperature.gpu,utilization.gpu,memory.used,memory.total,power.draw --format=csv,noheader".into(),
                    ],
                )
                .await);
            } else {
                out.push_str("unavailable: nvidia-smi not installed\n");
            }
        }
        Ok(ToolOutput::ok(out.trim_end().to_string()))
    }
}

// ---------------------------------------------------------------- power
// ---------------------------------------------------------------- audio

pub struct Audio {
    contract: ToolContract,
}

impl Audio {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "audio",
                "PipeWire audio state: sinks, sources, defaults, volumes (wpctl status) and which applications are using the microphone.",
                json!({"type":"object","properties":{}}),
            ),
        }
    }
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Audio {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let _ = parse::<SectionArgs>(input)?;
        let mut out = String::new();
        out.push_str("## wpctl status\n");
        out.push_str(&run(&ctx, vec!["wpctl".into(), "status".into()]).await);
        out.push_str("\n## microphone users\n");
        if super::exec::which("pw-dump") {
            match exec(&ctx, &["pw-dump".to_string()]).run().await {
                Ok(r) => {
                    let v: Value = serde_json::from_str(&r.stdout).unwrap_or(Value::Array(vec![]));
                    let mut users = Vec::new();
                    if let Value::Array(nodes) = v {
                        for n in nodes {
                            let info = &n["info"];
                            if info.get("props").and_then(|p| p.get("media.class")).and_then(Value::as_str)
                                == Some("Stream/Input/Audio")
                            {
                                let name = info["props"]["application.name"].as_str().unwrap_or("?");
                                let pid = info["props"]["application.process.id"].as_str().unwrap_or("?");
                                users.push(format!("{name} (pid {pid})"));
                            }
                        }
                    }
                    out.push_str(&if users.is_empty() { "(no app is recording)".to_string() } else { users.join("\n") });
                }
                Err(e) => out.push_str(&format!("unavailable: {e}\n")),
            }
        } else {
            out.push_str("unavailable: pw-dump not installed\n");
        }
        Ok(ToolOutput::ok(out))
    }
}

// ---------------------------------------------------------------- bluetooth

pub struct Bluetooth {
    contract: ToolContract,
}

impl Bluetooth {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "bluetooth",
                "Bluetooth adapters and paired devices (bluetoothctl); connected devices with details.",
                json!({"type":"object","properties":{}}),
            ),
        }
    }
}

impl Default for Bluetooth {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Bluetooth {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let _ = parse::<SectionArgs>(input)?;
        let mut out = String::new();
        out.push_str("## adapter\n");
        out.push_str(&run(&ctx, vec!["bluetoothctl".into(), "show".into()]).await);
        out.push_str("\n## devices\n");
        let devices = run(&ctx, vec!["bluetoothctl".into(), "devices".into()]).await;
        out.push_str(&devices);
        for line in devices.lines() {
            if let Some(mac) = line.split_whitespace().nth(1) {
                if line.contains("Mesh") {
                    continue;
                }
                let info = run(&ctx, vec!["bluetoothctl".into(), "info".into(), mac.to_string()]).await;
                if info.contains("Connected: yes") {
                    out.push_str(&format!("\n### connected {mac}\n{info}"));
                }
            }
        }
        Ok(ToolOutput::ok(out))
    }
}

// ---------------------------------------------------------------- crashes / drivers / disk_health
pub struct Drivers {
    contract: ToolContract,
}

impl Drivers {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "drivers",
                "Driver state: DKMS modules per kernel, Secure Boot, recommended drivers, NVIDIA module version.",
                json!({"type":"object","properties":{}}),
            ),
        }
    }
}

impl Default for Drivers {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Drivers {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let _ = parse::<SectionArgs>(input)?;
        let mut out = String::new();
        out.push_str("## kernel\n");
        out.push_str(&read_trim("/proc/sys/kernel/osrelease").await.unwrap_or_default());
        out.push_str("\n\n## dkms status\n");
        out.push_str(&run(&ctx, vec!["dkms".into(), "status".into()]).await);
        out.push_str("\n## secure boot\n");
        out.push_str(&run(&ctx, vec!["mokutil".into(), "--sb-state".into()]).await);
        if crate::platform::package_manager() == crate::platform::PackageManager::Apt {
            out.push_str("\n## ubuntu-drivers\n");
            out.push_str(&run(&ctx, vec!["ubuntu-drivers".into(), "list".into()]).await);
        }
        out.push_str("\n## nvidia module\n");
        out.push_str(&read_trim("/proc/driver/nvidia/version").await.unwrap_or_else(|| "not loaded".into()));
        Ok(ToolOutput::ok(out))
    }
}
