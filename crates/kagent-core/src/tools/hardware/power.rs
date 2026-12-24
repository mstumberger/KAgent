//! The `power` tool (moved from hardware.rs).

use async_trait::async_trait;
use serde_json::{json, Value};

use super::super::{parse, read_trim};
use super::{ro_contract, run, SectionArgs};
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};

pub struct Power {
    contract: ToolContract,
}

impl Power {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "power",
                "Power state: batteries, AC, active power profile, CPU governors.",
                json!({"type":"object","properties":{}}),
            ),
        }
    }
}

impl Default for Power {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Power {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let _ = parse::<SectionArgs>(input)?;
        let mut out = String::new();
        out.push_str("## batteries\n");
        let mut found = false;
        if let Ok(mut rd) = tokio::fs::read_dir("/sys/class/power_supply").await {
            while let Ok(Some(e)) = rd.next_entry().await {
                let p = e.path();
                let kind = read_trim(p.join("type")).await.unwrap_or_default();
                if kind != "Battery" && kind != "Mains" {
                    continue;
                }
                found = true;
                if kind == "Battery" {
                    out.push_str(&format!(
                        "battery {}: {}%, {}\n",
                        p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                        read_trim(p.join("capacity")).await.unwrap_or_else(|| "?".into()),
                        read_trim(p.join("status")).await.unwrap_or_else(|| "?".into()),
                    ));
                    if let (Some(en), Some(ef)) = (
                        read_trim(p.join("energy_now")).await.and_then(|v| v.parse::<f64>().ok()),
                        read_trim(p.join("energy_full")).await.and_then(|v| v.parse::<f64>().ok()),
                    ) {
                        out.push_str(&format!("  health: {:.0}% (design full {:.0} Wh)\n", en / ef * 100.0, ef / 1_000_000.0));
                    }
                    if let Some(pn) = read_trim(p.join("power_now")).await.and_then(|v| v.parse::<f64>().ok()) {
                        out.push_str(&format!("  draw: {:.1} W\n", pn / 1_000_000.0));
                    }
                } else {
                    out.push_str(&format!(
                        "AC online: {}\n",
                        read_trim(p.join("online")).await.unwrap_or_else(|| "?".into())
                    ));
                }
            }
        }
        if !found {
            out.push_str("(none)\n");
        }
        out.push_str("\n## profile\n");
        out.push_str(&run(&ctx, vec!["powerprofilesctl".into(), "get".into()]).await);
        out.push_str("\n## cpu governors\n");
        let mut govs = Vec::new();
        if let Ok(mut rd) = tokio::fs::read_dir("/sys/devices/system/cpu/cpufreq").await {
            while let Ok(Some(e)) = rd.next_entry().await {
                if let Some(g) = read_trim(e.path().join("scaling_governor")).await {
                    if !govs.contains(&g) {
                        govs.push(g);
                    }
                }
            }
        }
        out.push_str(&if govs.is_empty() { "(unavailable)".into() } else { govs.join(", ") });
        Ok(ToolOutput::ok(out))
    }
}
