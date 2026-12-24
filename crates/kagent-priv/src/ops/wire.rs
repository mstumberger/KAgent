//! The wire types of the helper: the request (`Op`), the answer (`Response`) and a refusal (`Fail`). Moved from ops.rs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Op {
    SysctlSet { key: String, value: String, #[serde(default = "yes")] persist: bool },
    Modprobe { module: String, #[serde(default)] remove: bool, #[serde(default)] params: BTreeMap<String, String> },
    ModprobeConf { module: String, #[serde(default)] params: BTreeMap<String, String> },
    Systemctl { action: String, unit: String },
    /// apt, dnf or pacman (detected by the helper). `apt` is the pre-2026-11-24 name,
    /// still accepted so old undo records work.
    #[serde(alias = "apt")]
    Package { action: String, packages: Vec<String>, #[serde(default)] simulate: bool },
    WriteFile { path: String, #[serde(default)] content: String, #[serde(default = "mode644")] mode: String, #[serde(default)] delete: bool },
    ReadRoot { path: String, #[serde(default)] tail_lines: Option<usize> },
    Kill { pid: i64, signal: String },
    Smartctl { device: String },
    #[serde(alias = "ufw_status")]
    FirewallStatus {},
    Bpftrace { script: String, seconds: u64, #[serde(default)] path_prefix: Option<String> },
    ShellRoot { command: String },
    /// Refresh the package lists (priv-ops.md section 6): nothing but the name.
    PackageUpdate {},
    /// Install the available upgrades, never removing a package (section 6).
    PackageUpgrade { #[serde(default)] security_only: bool },
    PackageStop {},
    Info {},
    /// This PC's own DNS questions or connections for 1-30 s, metadata only (section 9).
    NetCapture { iface: String, seconds: u64, kind: String },
}

fn yes() -> bool {
    true
}
fn mode644() -> String {
    "0644".into()
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub ok: bool,
    pub op: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stderr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// The answer of `info` (section 6.7).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info: Option<Value>,
    /// The answer of `net_capture` (section 9): records of metadata, never payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<Value>,
}

#[derive(Debug)]
pub(crate) struct Fail {
    pub code: &'static str,
    pub message: String,
}

pub(crate) fn fail<T>(code: &'static str, message: impl Into<String>) -> Result<T, Fail> {
    Err(Fail { code, message: message.into() })
}
