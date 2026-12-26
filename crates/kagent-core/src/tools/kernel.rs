//! Kernel tools: kernel_info, kernel_module, sysctl (tools.md section 2).

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::exec::exec;
use super::{parse, read_trim};
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

mod sysctl;
pub use sysctl::{valid_sysctl_key, Sysctl};

const TAINT_FLAGS: [(u64, char, &str); 19] = [
    (0, 'P', "proprietary module"),
    (1, 'F', "forced load"),
    (2, 'S', "out-of-spec system (Secure Boot out of spec)"),
    (3, 'R', "forced unload"),
    (4, 'M', "machine check"),
    (5, 'B', "bad page"),
    (6, 'U', "user request"),
    (7, 'D', "kernel died (oops)"),
    (8, 'A', "ACPI table overridden"),
    (9, 'W', "warning"),
    (10, 'C', "staging driver"),
    (11, 'I', "firmware workaround"),
    (12, 'O', "out-of-tree module"),
    (13, 'E', "unsigned module"),
    (14, 'L', "soft lockup"),
    (15, 'K', "live patched"),
    (16, 'X', "auxiliary"),
    (17, 'T', "struct randomization"),
    (18, 'N', "in-kernel test"),
];

pub fn decode_taint(value: u64) -> Vec<(char, String)> {
    TAINT_FLAGS
        .iter()
        .filter(|(bit, _, _)| value & (1 << bit) != 0)
        .map(|(_, letter, meaning)| (*letter, (*meaning).to_string()))
        .collect()
}

// ---------------------------------------------------------------- kernel_info

pub struct KernelInfo {
    contract: ToolContract,
}

impl KernelInfo {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "kernel_info",
                "Kernel facts: version, boot command line, taint flags (decoded), loaded modules (filterable), kernel log (journalctl -k).",
                json!({"type":"object","properties":{
                    "section":{"type":"string","enum":["version","cmdline","taint","modules","log"],"description":"omit for version+cmdline+taint"},
                    "filter":{"type":"string","description":"modules: name substring; log: case-insensitive substring"},
                    "lines":{"type":"integer","description":"log lines, default 100, max 500"}
                }}),
            )
            .timeout(20_000, 60_000),
        }
    }
}

impl Default for KernelInfo {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct KernelInfoArgs {
    section: Option<String>,
    filter: Option<String>,
    lines: Option<usize>,
}

#[async_trait]
impl Tool for KernelInfo {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: KernelInfoArgs = parse(input)?;
        let want = args.section.as_deref();
        let mut out = String::new();
        let all = want.is_none();
        if all || matches!(want, Some("version")) {
            out.push_str(&format!("## version\n{}\n\n", read_trim("/proc/version").await.unwrap_or_else(|| "unavailable".into())));
        }
        if all || matches!(want, Some("cmdline")) {
            out.push_str(&format!("## cmdline\n{}\n\n", read_trim("/proc/cmdline").await.unwrap_or_else(|| "unavailable".into())));
        }
        if all || matches!(want, Some("taint")) {
            let v: u64 = read_trim("/proc/sys/kernel/tainted").await.and_then(|s| s.parse().ok()).unwrap_or(0);
            out.push_str(&format!("## taint\n{v}\n"));
            let flags = decode_taint(v);
            if flags.is_empty() {
                out.push_str("not tainted\n\n");
            } else {
                for (letter, meaning) in flags {
                    out.push_str(&format!("{letter}: {meaning}\n"));
                }
                out.push('\n');
            }
        }
        if matches!(want, Some("modules")) {
            out.push_str(&self.modules(&args.filter).await);
        }
        if matches!(want, Some("log")) {
            let lines = args.lines.unwrap_or(100).clamp(1, 500);
            let mut argv = vec![
                "journalctl".to_string(),
                "-k".into(),
                "-n".into(),
                lines.to_string(),
                "--no-pager".into(),
                "-o".into(),
                "short-iso".into(),
            ];
            if let Some(f) = args.filter.as_deref().filter(|f| !f.is_empty()) {
                argv.push("--grep".into());
                argv.push(f.to_string());
            }
            let r = exec(&ctx, &argv).run().await;
            out.push_str("## log\n");
            out.push_str(&match r {
                Ok(r) => r.render(),
                Err(e) => format!("unavailable: {e}\n"),
            });
        }
        Ok(ToolOutput::ok(out.trim_end().to_string()))
    }
}

impl KernelInfo {
    async fn modules(&self, filter: &Option<String>) -> String {
        let filter = filter.as_deref().map(str::to_lowercase);
        let raw = read_trim("/proc/modules").await.unwrap_or_default();
        let mut rows: Vec<String> = raw
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.len() < 4 {
                    return None;
                }
                if let Some(fl) = &filter {
                    if !f[0].to_lowercase().contains(fl.as_str()) {
                        return None;
                    }
                }
                Some(format!("{:<28} {:>10} {:>8} {} {}", f[0], f[1], f[2], f[3], f.get(4).unwrap_or(&"")))
            })
            .collect();
        rows.sort();
        let mut out = format!("## modules ({} loaded)\n", rows.len());
        for r in rows.iter().take(500) {
            out.push_str(r);
            out.push('\n');
        }
        out.push_str(&crate::util::more_note(rows.len(), 500, "pass `filter` with part of a module name"));
        out
    }
}

// ---------------------------------------------------------------- kernel_module

pub struct KernelModule {
    contract: ToolContract,
}

impl KernelModule {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "kernel_module",
                "Inspect a kernel module (modinfo, loaded state, current parameters), or load/unload it and set persistent parameters (root helper; load/unload/set_params always ask).",
                json!({"type":"object","required":["action","module"],"properties":{
                    "action":{"type":"string","enum":["info","load","unload","set_params"]},
                    "module":{"type":"string","description":"module name, e.g. btusb"},
                    "params":{"type":"object","description":"load/set_params: key -> value strings","additionalProperties":{"type":"string"}},
                    "persist":{"type":"boolean","description":"set_params: write /etc/modprobe.d/kagent-<module>.conf"}
                }}),
            )
            .mutating(SideEffect::Kernel, Risk::High)
            .privileged()
            .timeout(30_000, 60_000),
        }
    }
}

impl Default for KernelModule {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct ModuleArgs {
    action: Option<String>,
    module: Option<String>,
    params: Option<std::collections::BTreeMap<String, String>>,
    persist: Option<bool>,
}

fn module_loaded_sync(module: &str) -> bool {
    // /proc/modules and /sys/module use underscores even when the name has dashes.
    std::path::Path::new(&format!("/sys/module/{}", module.replace('-', "_"))).exists()
}

#[async_trait]
impl Tool for KernelModule {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let module = input.get("module").and_then(Value::as_str).unwrap_or("?");
        let action = input.get("action").and_then(Value::as_str).unwrap_or("info");
        let mut a = CallAssessment::from_contract(
            &self.contract,
            format!("{action} module {module}"),
            format!("{action} {module}"),
        );
        if action == "info" {
            a = a.as_read_only();
        }
        a
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: ModuleArgs = parse(input)?;
        let module = args.module.clone().unwrap_or_default();
        if !valid_module_name(&module) {
            return Ok(ToolOutput::error(format!("invalid module name '{module}'")));
        }
        match args.action.as_deref() {
            Some("info") => {
                let r = exec(&ctx, &["modinfo".to_string(), module.clone()]).run().await;
                let loaded = read_trim("/proc/modules")
                    .await
                    .unwrap_or_default()
                    .lines()
                    .any(|l| l.starts_with(&format!("{} ", module.replace('-', "_"))));
                let mut out = format!("## modinfo {module}\n");
                out.push_str(&match r {
                    Ok(r) => r.render(),
                    Err(e) => format!("unavailable: {e}\n"),
                });
                out.push_str(&format!("\n## state\nloaded: {loaded}\n"));
                if loaded {
                    out.push_str("## parameters\n");
                    let dir = format!("/sys/module/{}/parameters", module.replace('-', "_"));
                    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
                        while let Ok(Some(e)) = rd.next_entry().await {
                            if let Some(name) = e.file_name().to_str() {
                                let v = read_trim(Path::new(&dir).join(name)).await.unwrap_or_default();
                                out.push_str(&format!("{name} = {v}\n"));
                            }
                        }
                    }
                }
                Ok(ToolOutput::ok(out))
            }
            Some("load") | Some("unload") => {
                let remove = args.action.as_deref() == Some("unload");
                let params = if remove { Default::default() } else { args.params.unwrap_or_default() };
                let summary = if remove { format!("modprobe -r {module}") } else { format!("modprobe {module}") };
                super::privop::apply_root(&ctx, "kernel_module", &summary, json!({"op": "modprobe", "module": module, "remove": remove, "params": params})).await
            }
            Some("set_params") => {
                let params = args.params.unwrap_or_default();
                let summary = format!("set {module} parameters {} (/etc/modprobe.d/kagent-{module}.conf)", json!(params));
                let mut out = super::privop::apply_root(&ctx, "kernel_module", &summary, json!({"op": "modprobe_conf", "module": module, "params": params})).await?;
                if args.persist == Some(false) {
                    out.content.push_str("note: parameters are always persisted through /etc/modprobe.d; they apply the next time the module loads.\n");
                } else if module_loaded_sync(&module) {
                    out.content.push_str("note: the module is loaded; new parameters apply after `kernel_module unload` + `load` or a reboot.\n");
                }
                Ok(out)
            }
            Some(other) => Ok(ToolOutput::error(format!("unknown action {other}"))),
            None => Ok(ToolOutput::error("action is required")),
        }
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let module = input.get("module").and_then(Value::as_str)?;
        let state = if module_loaded_sync(module) { "loaded" } else { "not loaded" };
        let users = read_trim("/proc/modules").await.unwrap_or_default().lines()
            .find(|l| l.starts_with(&format!("{} ", module.replace('-', "_"))))
            .and_then(|l| l.split_whitespace().nth(3).map(|u| u.trim_end_matches(',').to_string()))
            .filter(|u| u != "-")
            .map(|u| format!("\nused by: {u}"))
            .unwrap_or_default();
        Some(format!("{module}: currently {state}{users}"))
    }
}

pub fn valid_module_name(m: &str) -> bool {
    !m.is_empty() && m.len() <= 64 && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[cfg(test)]
mod tests;
