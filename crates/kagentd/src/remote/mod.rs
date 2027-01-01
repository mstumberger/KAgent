//! Remote access in the daemon (docs/specs/remote.md): the Gateway key, the Paired devices, the door that tells a remote request from the
//! window's, and the class of every route. SECURITY: a condition that fails or cannot be read is a no, and no answer, log line or audit
//! line holds the key or its hash.

pub mod class;
pub mod control;
pub mod devices;
pub mod door;
pub mod failures;
pub mod gateway;
pub mod http;
pub mod key;
pub mod pairing;
mod proof;
mod qr;
pub mod revoke;
pub mod save;
pub mod sessions;
mod stays;
pub mod step_up;
pub mod unit;
pub mod view;
pub mod work;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_control;
#[cfg(test)]
mod tests_door;
#[cfg(test)]
mod tests_failures;
#[cfg(test)]
mod tests_pairing;
#[cfg(test)]
mod tests_revoke;
#[cfg(test)]
mod tests_routes;
#[cfg(test)]
mod tests_seccheck;
#[cfg(test)]
mod tests_seccheck_records;
#[cfg(test)]
mod tests_seccheck_revision;
#[cfg(test)]
mod tests_seccheck_secrets;
#[cfg(test)]
mod tests_seccheck_settings;
#[cfg(test)]
mod tests_sessions;
#[cfg(test)]
mod tests_step_up;
#[cfg(test)]
mod tests_step_up_cards;
#[cfg(test)]
pub(crate) mod tests_tools;
#[cfg(test)]
mod tests_every_tool;
#[cfg(test)]
mod tests_vectors;
#[cfg(test)]
mod tests_vectors_step_up;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::permission::PermissionBroker;
use kagent_core::protocol::AgentEvent;
use kagent_core::remote::{check, Around, Listen, Mode, Refusal, RemoteSection, KEY};
use serde_json::{json, Value};
use tokio::sync::{broadcast, watch};

use crate::notify::Notifier;
use crate::settings::Settings;

/// Refusals of a request with no device behind it are written at most this often per code: whoever reaches the port could fill the log.
const NOTE_EVERY: Duration = Duration::from_secs(60);

/// The event and the code of a line that is held back.
type Quiet = (&'static str, &'static str);

pub struct Remote {
    pub key: key::GatewayKey,
    pub devices: devices::Devices,
    /// The Gateway, while its control connection stands.
    control: control::Control,
    pairing: pairing::Pairing,
    sessions: sessions::Sessions,
    /// Asked by the tools that look at the screen (`kagent_core::remote::shown`).
    shown: OnceLock<Arc<kagent_core::remote::shown::Source>>,
    /// Tells the owner on the desktop of a new phone; `None`: nobody is told (a unit test).
    notifier: Option<Arc<Notifier>>,
    /// The Gateway's systemd unit; `None` for a daemon that leaves systemd alone.
    unit: Option<Arc<dyn unit::Unit>>,
    /// Why systemd did not do the last thing it was asked.
    unit_failed: Mutex<Option<String>>,
    settings: Arc<RwLock<Settings>>,
    settings_file: PathBuf,
    audit: Arc<AuditLog>,
    events: broadcast::Sender<AgentEvent>,
    /// The Step-ups that were asked and not answered yet.
    challenges: step_up::Challenges,
    /// The waiting cards; set when the daemon stands.
    cards: OnceLock<Arc<PermissionBroker>>,
    /// Changes when the Gateway key ends or the Gateway must run with other settings: every open remote socket and the control connection close.
    cut: watch::Sender<()>,
    /// Changes when a device was taken off the list: its sockets close.
    left: watch::Sender<()>,
    /// How long each device may be here.
    stays: stays::Stays,
    /// The devices whose connections the Gateway said it closed.
    dropped: broadcast::Sender<String>,
    /// Stops what a device started; set when the daemon stands.
    work: OnceLock<Arc<dyn revoke::Work>>,
    /// Per event and code: when its last line was written, and how many came since.
    quiet: Mutex<HashMap<Quiet, (Instant, u64)>>,
}

/// `settings.remote`, read by the parser of the Gateway: typed, every range checked. No key: the defaults, so off.
fn section(s: &Settings) -> Result<RemoteSection, Refusal> {
    s.extra.get(KEY).map_or_else(|| Ok(RemoteSection::default()), |v| RemoteSection::from_value(v.clone()))
}

/// Why `settings.remote` cannot be read, when it cannot: remote access is off then.
pub fn unreadable(s: &Settings) -> Option<String> {
    section(s).err().map(|why| why.to_string())
}

/// The mode the settings name; settings that cannot be read are off.
pub fn mode(s: &Settings) -> Mode {
    section(s).map(|r| r.mode).unwrap_or_default()
}

/// What remote access reaches beside the daemon. The default is nothing.
#[derive(Default)]
pub struct Outside {
    /// How systemd is asked to start and stop the Gateway.
    pub unit: Option<Arc<dyn unit::Unit>>,
    pub notifier: Option<Arc<Notifier>>,
}

impl Remote {
    /// The daemon runs: the tools that look at the screen ask whether a pairing code is on it, and a phone that never came is forgotten.
    pub fn start(self: &Arc<Self>) {
        let remote = Arc::downgrade(self);
        let source: Arc<kagent_core::remote::shown::Source> = Arc::new(move || remote.upgrade().is_some_and(|r| r.code_in_force()));
        kagent_core::remote::shown::follow(self.shown.get_or_init(|| source));
        self.forget_unseen_later();
    }

    /// Reads what `<config>` holds; makes no file. `outside`: what it reaches beside the daemon, systemd and the desktop.
    pub fn open(config: &Path, settings: Arc<RwLock<Settings>>, audit: Arc<AuditLog>, events: broadcast::Sender<AgentEvent>, outside: Outside) -> Arc<Self> {
        let remote = Self {
            key: key::GatewayKey::load(config),
            devices: devices::Devices::load(config.join("remote-devices.json")),
            control: Default::default(),
            pairing: Default::default(),
            sessions: Default::default(),
            shown: OnceLock::new(),
            notifier: outside.notifier,
            unit: outside.unit,
            unit_failed: Default::default(),
            settings,
            settings_file: config.join("settings.json"),
            audit,
            events,
            challenges: Default::default(),
            cards: OnceLock::new(),
            cut: watch::Sender::new(()),
            left: watch::Sender::new(()),
            stays: Default::default(),
            dropped: broadcast::channel(64).0,
            work: OnceLock::new(),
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

    /// Close the control connection and every remote socket: until a Gateway stands again nobody is in. What ends with the Gateway, a
    /// pairing code too, has ended when this returns; the sockets close a moment later.
    fn cut_off(&self) {
        self.cut.send_replace(());
        self.challenges.forget(&revoke::Whose::Every);
        self.detach(None, control::CUT);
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
    fn note_quietly(&self, event: &'static str, code: &'static str, now: Instant) {
        let count = {
            let mut quiet = self.quiet.lock().unwrap();
            match quiet.get_mut(&(event, code)) {
                Some((last, waiting)) if now.saturating_duration_since(*last) < NOTE_EVERY => {
                    *waiting += 1;
                    return;
                }
                other => {
                    let count = 1 + other.map_or(0, |(_, waiting)| *waiting);
                    quiet.insert((event, code), (now, 0));
                    count
                }
            }
        };
        self.note(json!({"event": event, "code": code, "count": count}));
    }
}
