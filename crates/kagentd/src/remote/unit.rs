//! The Gateway's systemd user unit (remote.md sections 3.2, 4.4 and 14): started, restarted and stopped with fixed argument lists, and what
//! systemd knows of its last end. A daemon under `KAGENT_HOME` leaves systemd alone (as `startup_unit.rs`).

use std::net::IpAddr;
use std::process::Stdio;
use std::sync::Arc;

use kagent_core::agent::hooks::protect::gateway::UNIT;
use kagent_core::platform::trusted::{find, Found};
use kagent_core::remote::{Listen, Refusal};

/// `systemctl --user` with these arguments: what it printed, or why it failed.
pub trait Unit: Send + Sync {
    fn systemctl(&self, args: &[&str]) -> Result<String, String>;
}

struct Systemd;

impl Unit for Systemd {
    fn systemctl(&self, args: &[&str]) -> Result<String, String> {
        // The system's own program, never one of `PATH`.
        let Found::Trusted(program) = find("systemctl") else { return Err("systemctl was not found".into()) };
        let out = kagent_core::footprint::std_command(&program).arg("--user").args(args).stdin(Stdio::null()).output().map_err(|e| format!("systemctl did not start: {}", e.kind()))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        Err(match out.status.code() {
            Some(code) => format!("systemctl {} ended with status {code}", args[0]),
            None => format!("systemctl {} was stopped by a signal", args[0]),
        })
    }
}

pub fn of_this_process() -> Option<Arc<dyn Unit>> {
    std::env::var_os("KAGENT_HOME").is_none_or(|v| v.is_empty()).then(|| Arc::new(Systemd) as Arc<dyn Unit>)
}

/// Start the Gateway with the settings now in force (also one that systemd left stopped), or stop it.
pub fn apply(unit: &dyn Unit, on: bool) -> Result<(), String> {
    if on {
        unit.systemctl(&["enable", UNIT])?;
        unit.systemctl(&["restart", UNIT]).map(drop)
    } else {
        unit.systemctl(&["disable", "--now", UNIT]).map(drop)
    }
}

/// What systemd says of the unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Last {
    /// It runs, or systemd is about to start it again. The status is that of the end before, 0 for none.
    Going(u8),
    Ended(u8),
    Unknown,
}

pub fn last(unit: &dyn Unit) -> Last {
    let Ok(text) = unit.systemctl(&["show", UNIT, "--property=ActiveState,ExecMainStatus"]) else { return Last::Unknown };
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(str::trim);
    let status = value("ExecMainStatus").and_then(|s| s.parse::<u8>().ok());
    match (value("ActiveState"), status) {
        (Some("active" | "activating" | "reloading" | "deactivating"), s) => Last::Going(s.unwrap_or(0)),
        (Some("failed" | "inactive"), Some(s)) => Last::Ended(s),
        _ => Last::Unknown,
    }
}

/// The sentence of a status (section 4.4). systemd keeps the number only, so what a sentence is about comes from the settings now in force,
/// and what they do not tell is in the Gateway's log.
pub fn sentence(status: u8, listen: &Listen, daemon_port: u16) -> String {
    const LOG: &str = "the Gateway's log says which one: journalctl --user -u kagent-gateway";
    match status {
        20 => Refusal::Certificate(LOG.into()).to_string(),
        21 => format!("refused: a file of the Gateway's folder is not safe; {LOG}"),
        22 => Refusal::NoKey.to_string(),
        23 => {
            let at: IpAddr = listen.address;
            Refusal::CannotListen(at, listen.port, "the address is not of this machine or the port is taken".into()).to_string()
        }
        24 => Refusal::KeyRefused.to_string(),
        25 => Refusal::Root.to_string(),
        26 => Refusal::NoDaemon(daemon_port).to_string(),
        // 10 to 19 and 27 are of the settings, and those now in force passed their check.
        n => format!("the Gateway ended with status {n}"),
    }
}
