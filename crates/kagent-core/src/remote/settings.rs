//! `settings.remote` (remote.md section 3.1). Typed, unknown keys refused, every range checked. The conditions of a mode are `check.rs`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{one_line, Refusal, DAEMON_PORT};

pub const KEY: &str = "remote";
/// What `publicAcknowledgement` must be for mode `public`, letter for letter.
pub const ACKNOWLEDGEMENT: &str = "I understand that anyone on the internet can reach this Gateway";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    Lan,
    Vpn,
    Public,
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Mode::Off => "off",
            Mode::Lan => "lan",
            Mode::Vpn => "vpn",
            Mode::Public => "public",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteSection {
    pub mode: Mode,
    /// The IP address the Gateway listens on, never a name.
    pub address: String,
    pub port: u16,
    /// The name or address the phone connects to; empty: `address`.
    pub advertise: String,
    /// Where the pairing listener opens; empty: `address` in `lan`, none in `vpn` and `public`.
    pub pairing_address: String,
    pub pairing_port: u16,
    pub public_acknowledgement: String,
    pub cert_file: String,
    pub key_file: String,
    pub push: PushSection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PushSection {
    pub enabled: bool,
    pub project_id: String,
    pub application_id: String,
    pub api_key: String,
    pub sender_id: String,
    pub long_turn_sec: u32,
}

impl Default for RemoteSection {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            address: String::new(),
            port: 7443,
            advertise: String::new(),
            pairing_address: String::new(),
            pairing_port: 7444,
            public_acknowledgement: String::new(),
            cert_file: String::new(),
            key_file: String::new(),
            push: PushSection::default(),
        }
    }
}

impl Default for PushSection {
    fn default() -> Self {
        Self { enabled: false, project_id: String::new(), application_id: String::new(), api_key: String::new(), sender_id: String::new(), long_turn_sec: 60 }
    }
}

impl RemoteSection {
    /// The section of a whole `settings.json`. No key `remote`: the defaults, so off. Anything that cannot be read is a refusal.
    pub fn from_settings(text: &[u8]) -> Result<Self, Refusal> {
        let mut all: serde_json::Map<String, Value> = serde_json::from_slice(text).map_err(unreadable)?;
        match all.remove(KEY) {
            Some(v) => Self::from_value(v),
            None => Ok(Self::default()),
        }
    }

    /// The section itself, typed and with every range checked.
    pub fn from_value(section: Value) -> Result<Self, Refusal> {
        // serde takes a list for a struct (`[]` would be all defaults): an object is demanded first.
        for (key, v) in [(KEY, Some(&section)), ("push", section.get("push"))] {
            if v.is_some_and(|v| !v.is_object()) {
                return Err(Refusal::Settings(format!("{key} is not an object")));
            }
        }
        let section: Self = serde_json::from_value(section).map_err(unreadable)?;
        section.validate()?;
        Ok(section)
    }

    /// The type and range of every key, whatever the mode is (status 10).
    pub fn validate(&self) -> Result<(), Refusal> {
        let bad = |why: String| Err(Refusal::Settings(why));
        for (key, port) in [("port", self.port), ("pairingPort", self.pairing_port)] {
            if port < 1024 {
                return bad(format!("{key} must be between 1024 and 65535, not {port}"));
            }
        }
        if self.advertise.len() > 253 || !self.advertise.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
            return bad("advertise is a name or an IP address: at most 253 letters, digits, '.', '-' and ':'".into());
        }
        for (key, path) in [("certFile", &self.cert_file), ("keyFile", &self.key_file)] {
            if !path.is_empty() && (!path.starts_with('/') || path.chars().any(char::is_control)) {
                return bad(format!("{key} must be an absolute path"));
            }
        }
        let p = &self.push;
        let values = [("projectId", &p.project_id), ("applicationId", &p.application_id), ("apiKey", &p.api_key), ("senderId", &p.sender_id)];
        for (key, value) in values {
            if value.chars().count() > 200 || value.chars().any(char::is_control) {
                return bad(format!("push.{key} must be at most 200 printable characters"));
            }
            if p.enabled && value.is_empty() {
                return bad(format!("push.enabled needs push.{key}"));
            }
        }
        if !(10..=3600).contains(&p.long_turn_sec) {
            return bad(format!("push.longTurnSec must be between 10 and 3600, not {}", p.long_turn_sec));
        }
        Ok(())
    }
}

fn unreadable(e: serde_json::Error) -> Refusal {
    Refusal::Settings(one_line(&e.to_string()))
}

/// The port of the daemon: 7878, or `KAGENT_PORT` under `KAGENT_HOME` only (the rule of `kagentd/src/paths.rs`).
pub(super) fn daemon_port(under_kagent_home: bool, kagent_port: Option<&str>) -> u16 {
    kagent_port.filter(|_| under_kagent_home).and_then(|p| p.parse().ok()).filter(|p| *p >= 1024).unwrap_or(DAEMON_PORT)
}
