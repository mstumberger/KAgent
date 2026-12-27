//! Remote access in the daemon (docs/specs/remote.md): the Gateway key, the Paired devices, the door that tells a remote request from the
//! window's, and the class of every route. SECURITY: a condition that fails or cannot be read is a no, and no answer, log line or audit
//! line holds the key or its hash.

pub mod class;
pub mod control;
pub mod devices;
pub mod door;
pub mod gateway;
pub mod http;
pub mod key;
pub mod save;
pub mod step_up;
pub mod unit;
pub mod view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_control;
#[cfg(test)]
mod tests_door;
#[cfg(test)]
mod tests_routes;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::protocol::AgentEvent;
use kagent_core::remote::{check, Around, Listen, Mode, Refusal, RemoteSection, KEY};
use serde_json::{json, Value};
use tokio::sync::{broadcast, watch};

use crate::settings::Settings;

/// Refusals of a request with no device behind it are written at most this often per code: whoever reaches the port could fill the log.
const NOTE_EVERY: Duration = Duration::from_secs(60);

pub struct Remote {
    pub key: key::GatewayKey,
    pub devices: devices::Devices,
    /// The Gateway, while its control connection stands.
    control: control::Control,
    /// The Gateway's systemd unit; `None` for a daemon that leaves systemd alone.
    unit: Option<Arc<dyn unit::Unit>>,
    /// Why systemd did not do the last thing it was asked.
    unit_failed: Mutex<Option<String>>,
    settings: Arc<RwLock<Settings>>,
    settings_file: PathBuf,
    audit: Arc<AuditLog>,
    events: broadcast::Sender<AgentEvent>,
    /// Changes when the Gateway key ends or the Gateway must run with other settings: every open remote socket and the control connection close.
    cut: watch::Sender<()>,
    /// Per code: when its last line was written, and how many came since.
    quiet: Mutex<HashMap<&'static str, (Instant, u64)>>,
}

/// `settings.remote`, read by the parser of the Gateway: typed, every range checked. No key: the defaults, so off.
fn section(s: &Settings) -> Result<RemoteSection, Refusal> {
    s.extra.get(KEY).map_or_else(|| Ok(RemoteSection::default()), |v| RemoteSection::from_value(v.clone()))
}

/// The mode the settings name; settings that cannot be read are off.
pub fn mode(s: &Settings) -> Mode {
    section(s).map(|r| r.mode).unwrap_or_default()
}

impl Remote {
    /// Reads what `<config>` holds; makes no file. `unit`: how systemd is asked to start and stop the Gateway.
    pub fn open(config: &Path, settings: Arc<RwLock<Settings>>, audit: Arc<AuditLog>, events: broadcast::Sender<AgentEvent>, unit: Option<Arc<dyn unit::Unit>>) -> Arc<Self> {
        let remote = Self {
            key: key::GatewayKey::load(config),
            devices: devices::Devices::load(config.join("remote-devices.json")),
            control: Default::default(),
            unit,
            unit_failed: Default::default(),
            settings,
            settings_file: config.join("settings.json"),
            audit,
            events,
            cut: watch::Sender::new(()),
            quiet: Default::default(),
        };
        remote.after_settings();
        Arc::new(remote)
    }

    /// `settings.remote` was read or changed: the guards know the ports and the owner's certificate files (remote.md section 3.3). A
    /// section that cannot be read names none: the guards keep what they knew, and the log says why remote access is off.
    pub fn after_settings(&self) {
        if let Ok(section) = section(&self.settings.read().unwrap()) {
            kagent_core::agent::hooks::protect::gateway::follow(section);
        }
        match self.listens() {
            Ok(_) | Err(Refusal::Off) => {}
            Err(why) => tracing::warn!("remote access is off: {why}"),
        }
    }

    /// Where the Gateway listens with the settings now in force, or why it does not start: its own check, so its own sentence (section 4.4).
    pub fn listens(&self) -> Result<Listen, Refusal> {
        check(&section(&self.settings.read().unwrap())?, Around::of_this_process())
    }

    /// A phone is let in only with settings the Gateway starts with. Anything else, unreadable settings too, is off.
    pub fn is_on(&self) -> bool {
        self.listens().is_ok()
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

    /// Close the control connection and every remote socket: until a Gateway stands again nobody is in.
    fn cut_off(&self) {
        self.cut.send_replace(());
    }

    fn key_changed(&self) {
        self.cut_off();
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
