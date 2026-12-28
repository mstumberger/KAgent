//! What the installed root helper says about itself (`info`, priv-ops.md section 6.7):
//! its API, its operations, and whether the owner switched the root shell on. Asked only
//! with the privilege method `sudo` (pkexec would show a password window for it), at
//! most every 30 seconds.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::tool::{PrivilegeMethod, ToolContext};

/// The helper API this daemon needs (update, upgrade, stop, info).
pub const EXPECTED_API: u64 = 2;
const FRESH: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperState {
    /// It answered `info`.
    Known { api: u64, version: String, ops: Vec<String>, root_shell: bool },
    /// An older helper: it does not know `info`.
    Older,
    /// Not asked or no answer: the reason.
    Unknown(String),
}

impl HelperState {
    pub fn root_shell(&self) -> Option<bool> {
        match self {
            Self::Known { root_shell, .. } => Some(*root_shell),
            Self::Older => Some(false),
            Self::Unknown(_) => None,
        }
    }

    pub fn older(&self) -> bool {
        matches!(self, Self::Older) || matches!(self, Self::Known { api, .. } if *api < EXPECTED_API)
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Known { api, version, ops, root_shell } => json!({"api": api, "version": version, "ops": ops, "rootShell": root_shell}),
            _ => Value::Null,
        }
    }
}

/// Ask the helper (or take the answer of the last 30 s).
pub async fn helper_state(ctx: &ToolContext) -> HelperState {
    let Ok(services) = ctx.services() else { return HelperState::Unknown("no services".into()) };
    let client = &services.priv_client;
    if let Some((at, s)) = client.info_cache.lock().unwrap().clone() {
        if at.elapsed() <= FRESH {
            return s;
        }
    }
    let state = match client.status() {
        "installed" if ctx.privilege == PrivilegeMethod::Sudo || client.is_direct() => {
            let mut short = ctx.clone();
            short.timeout = Duration::from_secs(10);
            match client.call(&short, &json!({"op": "info"})).await {
                Ok(r) if r.ok => {
                    let i = r.info.unwrap_or_default();
                    HelperState::Known {
                        api: i["api"].as_u64().unwrap_or(0),
                        version: i["version"].as_str().unwrap_or("").to_string(),
                        ops: i["ops"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default(),
                        root_shell: i["rootShell"].as_bool().unwrap_or(false),
                    }
                }
                Ok(r) if r.code.as_deref() == Some("invalid_input") => HelperState::Older,
                Ok(r) => HelperState::Unknown(r.message.unwrap_or_else(|| "the helper did not answer info".into())),
                Err(e) => HelperState::Unknown(format!("{e:#}")),
            }
        }
        "installed" => HelperState::Unknown("not asked: with pkexec every question would show a password window".into()),
        "unsafe" => HelperState::Unknown("the helper is not root-owned or is writable by others: reinstall it".into()),
        _ => HelperState::Unknown("the root helper is not installed".into()),
    };
    *client.info_cache.lock().unwrap() = Some((Instant::now(), state.clone()));
    state
}

/// The source tree the commands start in: the folder two levels above the daemon's binary (`target/release/kagentd`),
/// when it is one; otherwise a placeholder the owner replaces.
pub fn source_dir() -> String {
    let exe = std::env::current_exe().ok();
    exe.as_deref()
        .and_then(|p| p.parent()?.parent()?.parent())
        .filter(|d| d.join("Cargo.toml").is_file() && d.join("crates/kagent-priv").is_dir())
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "<the KAgent source folder>".into())
}

/// The commands the owner runs as root (printed, never run by KAgent): reinstall the helper, switch the root shell on
/// or off (priv-ops.md sections 6.8 and 7).
pub fn owner_commands(repo: &str) -> Value {
    let helper = super::privop::DEFAULT_HELPER;
    json!({
        "reinstall": [
            "# must print nothing: the agent can write this folder, so build the helper only from committed code you have read".to_string(),
            format!("git -C {repo} status --porcelain crates/kagent-priv Cargo.lock"),
            "# the commit the helper is built from: read its changes to crates/kagent-priv first".to_string(),
            format!("git -C {repo} log -1 --format=%H -- crates/kagent-priv"),
            format!("cd {repo}"),
            "cargo build --release -p kagent-priv".to_string(),
            format!("sudo install -o root -g root -m 0755 target/release/kagent-priv {helper}"),
        ],
        "enable": ["sudo mkdir -p /etc/kagent && sudo touch /etc/kagent/allow-root-shell"],
        "disable": ["sudo rm -f /etc/kagent/allow-root-shell"],
    })
}

/// The sentence of a refused root shell call (priv-ops.md section 7): the typed tools, and where to switch it on.
pub fn root_shell_refusal(why: &str) -> String {
    format!("not executed: {why}. Use a typed tool instead: package (update, upgrade, install, remove), systemd, sysctl, kernel_module. The owner can switch the root shell on in Settings -> General -> Root access, which prints the command he runs as root; KAgent never runs it.")
}

#[cfg(test)]
mod tests {
    /// Security review risk 1: the reinstall starts with the check that the helper's source is committed.
    #[test]
    fn the_reinstall_checks_the_source_first() {
        let c = super::owner_commands("/src/KAgent");
        let lines: Vec<&str> = c["reinstall"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
        assert!(lines[0].starts_with("# must print nothing: the agent can write this folder"));
        assert_eq!(lines[1], "git -C /src/KAgent status --porcelain crates/kagent-priv Cargo.lock");
        assert_eq!(lines[3], "git -C /src/KAgent log -1 --format=%H -- crates/kagent-priv");
        let build = lines.iter().position(|l| l.starts_with("cargo build")).unwrap();
        assert!(build > 3, "the check comes before the build");
    }
}
