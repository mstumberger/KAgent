//! Remote access in the daemon (docs/specs/remote.md): the Gateway key, the Paired devices, the door that tells a remote request from the
//! window's, and the class of every route. SECURITY: a condition that fails or cannot be read is a no, and no answer, log line or audit
//! line holds the key or its hash.

pub mod class;
pub mod devices;
pub mod door;
pub mod gateway;
pub mod http;
pub mod key;
pub mod step_up;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_door;
#[cfg(test)]
mod tests_routes;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::{broadcast, watch};

use crate::settings::Settings;

/// Refusals of a request with no device behind it are written at most this often per code: whoever reaches the port could fill the log.
const NOTE_EVERY: Duration = Duration::from_secs(60);

pub struct Remote {
    pub key: key::GatewayKey,
    pub devices: devices::Devices,
    settings: Arc<RwLock<Settings>>,
    audit: Arc<AuditLog>,
    events: broadcast::Sender<AgentEvent>,
    /// Changes when the Gateway key ends: every open remote socket closes.
    cut: watch::Sender<()>,
    /// Per code: when its last line was written, and how many came since.
    quiet: Mutex<HashMap<&'static str, (Instant, u64)>>,
}

/// The mode of `settings.remote` is one of those that let a phone in. Anything else, a word nobody knows too, is off. (Moves to the typed
/// struct of `kagent_core::remote` when that branch is joined.)
fn mode_is_on(s: &Settings) -> bool {
    matches!(s.extra.get("remote").and_then(|r| r.get("mode")).and_then(Value::as_str), Some("lan" | "vpn" | "public"))
}

/// The ports `settings.remote` names. (Moves to the typed struct too.)
fn ports(s: &Settings) -> Vec<u16> {
    ["port", "pairingPort"].iter().filter_map(|k| s.extra.get("remote")?.get(k)?.as_u64()).filter_map(|p| u16::try_from(p).ok()).collect()
}

impl Remote {
    /// Reads what `<config>` holds; makes no file.
    pub fn open(config: &Path, settings: Arc<RwLock<Settings>>, audit: Arc<AuditLog>, events: broadcast::Sender<AgentEvent>) -> Arc<Self> {
        let remote = Self {
            key: key::GatewayKey::load(config),
            devices: devices::Devices::load(config.join("remote-devices.json")),
            settings,
            audit,
            events,
            cut: watch::Sender::new(()),
            quiet: Default::default(),
        };
        remote.after_settings();
        Arc::new(remote)
    }

    /// `settings.remote` was read or changed: the shell's guard knows the ports (remote.md section 3.3).
    pub fn after_settings(&self) {
        kagent_core::agent::hooks::protect::gateway::set_ports(ports(&self.settings.read().unwrap()));
    }

    pub fn is_on(&self) -> bool {
        mode_is_on(&self.settings.read().unwrap())
    }

    /// Make the Gateway key; one that exists stops at once.
    pub fn issue_key(&self) -> Result<(), String> {
        let made = self.key.issue(chrono::Utc::now());
        // Also after a failure: then there is no key any more.
        self.key_changed();
        made?;
        self.note(json!({"event": "keyIssued"}));
        Ok(())
    }

    /// End all remote access. `Ok(false)`: there was no key.
    pub fn revoke_key(&self) -> Result<bool, String> {
        if !self.key.exists() {
            return Ok(false);
        }
        let gone = self.key.revoke();
        self.key_changed();
        self.note(json!({"event": "keyRevoked"}));
        gone.map(|()| true)
    }

    fn key_changed(&self) {
        self.cut.send_replace(());
        let _ = self.events.send(AgentEvent::RemoteChanged);
    }

    /// Changes when every remote socket must close. Subscribe before `authenticate`, so an end between the two is seen.
    pub fn cut(&self) -> watch::Receiver<()> {
        self.cut.subscribe()
    }

    /// One audit record of kind `remote` (remote.md section 13).
    fn note(&self, data: Value) {
        if let Err(e) = self.audit.append(AuditKind::Remote, "owner", data) {
            tracing::warn!("audit append failed: {e:#}");
        }
    }

    /// `note` for a refusal with no device behind it: at most one line a minute per code, with how many it stands for.
    fn note_quietly(&self, code: &'static str, now: Instant) {
        let count = {
            let mut quiet = self.quiet.lock().unwrap();
            match quiet.get_mut(code) {
                Some((last, waiting)) if now.saturating_duration_since(*last) < NOTE_EVERY => {
                    *waiting += 1;
                    return;
                }
                other => {
                    let count = 1 + other.map_or(0, |(_, waiting)| *waiting);
                    quiet.insert(code, (now, 0));
                    count
                }
            }
        };
        self.note(json!({"event": "refused", "code": code, "count": count}));
    }
}
