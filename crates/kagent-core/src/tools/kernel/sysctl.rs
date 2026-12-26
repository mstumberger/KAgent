//! The `sysctl` tool and its key checks (moved from kernel.rs).

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::{parse, read_trim};
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub struct Sysctl {
    contract: ToolContract,
}

impl Sysctl {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "sysctl",
                "Read kernel parameters (/proc/sys): get one key, list keys under a prefix, or set one through the root helper (set always asks; persisted in /etc/sysctl.d/99-kagent.conf by default; undoable).",
                json!({"type":"object","required":["action"],"properties":{
                    "action":{"type":"string","enum":["get","list","set"]},
                    "key":{"type":"string","description":"e.g. vm.swappiness; list: prefix such as net.ipv4"},
                    "value":{"type":"string","description":"set: new value"},
                    "persist":{"type":"boolean","description":"set: also write /etc/sysctl.d/99-kagent.conf (default true)"}
                }}),
            )
            .mutating(SideEffect::Kernel, Risk::High)
            .privileged()
            .timeout(10_000, 30_000),
        }
    }
}

impl Default for Sysctl {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct SysctlArgs {
    action: Option<String>,
    key: Option<String>,
    value: Option<String>,
    persist: Option<bool>,
}

pub fn valid_sysctl_key(key: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^[a-z0-9_]+(\.[a-z0-9_-]+)+$").unwrap()).is_match(key)
}

#[async_trait]
impl Tool for Sysctl {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("get");
        let key = input.get("key").and_then(Value::as_str).unwrap_or("?");
        let summary = match (action, input.get("value").and_then(Value::as_str)) {
            ("set", Some(v)) => format!("sysctl {key}={v}"),
            _ => format!("sysctl {action} {key}"),
        };
        let mut a = CallAssessment::from_contract(&self.contract, summary, format!("sysctl {action} {key}"));
        if action != "set" {
            a = a.as_read_only();
        }
        a
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: SysctlArgs = parse(input)?;
        match args.action.as_deref() {
            Some("get") => {
                let Some(key) = args.key.as_deref().filter(|k| valid_sysctl_key(k)) else {
                    return Ok(ToolOutput::error("get requires a valid key, e.g. vm.swappiness"));
                };
                let path = format!("/proc/sys/{}", key.replace('.', "/"));
                match read_trim(&path).await {
                    Some(v) => Ok(ToolOutput::ok(format!("{key} = {v}"))),
                    None => Ok(ToolOutput::error(format!("key {key} not found or unreadable"))),
                }
            }
            Some("list") => {
                let prefix = args.key.clone().unwrap_or_default();
                let root = if prefix.is_empty() {
                    "/proc/sys".to_string()
                } else {
                    format!("/proc/sys/{}", prefix.replace('.', "/"))
                };
                let mut rows = Vec::new();
                collect_keys(std::path::Path::new(&root), &prefix, &mut rows, 300).await;
                if rows.is_empty() {
                    return Ok(ToolOutput::error(format!("no keys found under {prefix}")));
                }
                let mut out = String::new();
                for (k, v) in rows {
                    out.push_str(&format!("{k} = {v}\n"));
                }
                Ok(ToolOutput::ok(out))
            }
            Some("set") => {
                let (Some(key), Some(value)) = (args.key.filter(|k| valid_sysctl_key(k)), args.value) else {
                    return Ok(ToolOutput::error("set requires a valid key and a value"));
                };
                let persist = args.persist.unwrap_or(true);
                let summary = format!("sysctl {key}={value}{}", if persist { " (persist)" } else { "" });
                super::super::privop::apply_root(&ctx, "sysctl", &summary, json!({"op": "sysctl_set", "key": key, "value": value, "persist": persist})).await
            }
            _ => Ok(ToolOutput::error("action must be get, list or set")),
        }
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let key = input.get("key").and_then(Value::as_str).filter(|k| valid_sysctl_key(k))?;
        let new = input.get("value").and_then(Value::as_str).unwrap_or("?");
        let old = read_trim(format!("/proc/sys/{}", key.replace('.', "/"))).await.unwrap_or_else(|| "(unknown key)".into());
        let persist = input.get("persist").and_then(Value::as_bool).unwrap_or(true);
        Some(format!("{key}: {old} -> {new}{}", if persist { "\npersisted in /etc/sysctl.d/99-kagent.conf" } else { "\nruntime only (lost on reboot)" }))
    }
}

async fn collect_keys(root: &Path, prefix: &str, out: &mut Vec<(String, String)>, max: usize) {
    // Iterative walk: /proc/sys nests only a few levels, and a worklist avoids
    // boxing a recursive future.
    let mut queue: Vec<(std::path::PathBuf, String)> = vec![(root.to_path_buf(), prefix.to_string())];
    while let Some((dir, prefix)) = queue.pop() {
        let Ok(mut rd) = tokio::fs::read_dir(&dir).await else { continue };
        let mut names: Vec<(std::ffi::OsString, std::path::PathBuf)> = Vec::new();
        while let Ok(Some(entry)) = rd.next_entry().await {
            names.push((entry.file_name(), entry.path()));
        }
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, path) in names {
            if out.len() >= max {
                return;
            }
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if path.is_dir() {
                let sub = if prefix.is_empty() { name.clone() } else { format!("{prefix}.{name}") };
                queue.push((path, sub));
            } else if path.is_file() {
                let key = if prefix.is_empty() { name.clone() } else { format!("{prefix}.{name}") };
                if let Some(v) = read_trim(&path).await {
                    out.push((key, v));
                }
            }
        }
    }
}
