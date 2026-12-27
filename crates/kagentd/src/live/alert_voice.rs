//! Alerts said in an open live session (network-guard.md section 13.3, S-23, S-24; alerts.md section 1, G6): a network alert by
//! `netguard.spoken`, any other by `watchers.spoken`; at a pause only, never over speech, an open call or a waiting question; at most
//! a few in 10 minutes, then one "and N more". The sentence is KAgent's own, with the text of the network only inside quotes, cleaned
//! and cut: the live model reads it as `[SAY]`, and nothing in it can answer a question (only the owner's transcript does).
//! `Queue` is the logic with no daemon in it (tested below); `AlertVoice` is the session's side on the daemon's events.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::protocol::AgentEvent;

use crate::net::guard::clean;
use crate::net::guard::settings::Spoken;
use crate::watch::{Alert, Severity};
use crate::AppState;

/// The window of the caps.
pub const WINDOW: Duration = Duration::from_secs(600);
/// A dedupe key is said at most once in this time in a session.
pub const KEY_AGAIN: Duration = Duration::from_secs(3600);
/// The cap of the alerts that are not the network's.
pub const OTHER_CAP: usize = 3;
/// Text from the network or another program is cut at this many characters inside its quotes.
pub const QUOTED: usize = 40;

/// Which alerts are said, read at the moment an alert is raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// `netguard.spoken`.
    pub network: Spoken,
    /// `netguard.spokenPer10Min`.
    pub network_cap: usize,
    /// `watchers.spoken`.
    pub watchers: bool,
    /// Quiet hours (`watchers.quietHours`) now.
    pub quiet_hours: bool,
}

impl Policy {
    /// Whether an alert of this kind and severity is said at all.
    pub fn says(&self, network: bool, severity: Severity) -> bool {
        // Quiet hours keep `review` off the voice, never `high` (S-23).
        if severity == Severity::Info || (severity == Severity::Review && self.quiet_hours) {
            return false;
        }
        if network {
            match self.network {
                Spoken::Off => false,
                Spoken::High => severity == Severity::High,
                Spoken::Review => true,
            }
        } else {
            self.watchers
        }
    }
}

/// One alert on its way to the voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub network: bool,
    pub severity: Severity,
    pub sentence: String,
}

#[derive(Debug, Default)]
struct Lane {
    said: VecDeque<Instant>,
    folded: usize,
    fold_said: Option<Instant>,
}

impl Lane {
    fn prune(&mut self, now: Instant) {
        self.said.retain(|t| now.duration_since(*t) < WINDOW);
    }
}

/// The alerts that wait to be said, and what was said in the window.
#[derive(Debug, Default)]
pub struct Queue {
    waiting: VecDeque<Item>,
    keys: HashMap<String, Instant>,
    network: Lane,
    other: Lane,
}

impl Queue {
    /// An alert raised (or its severity rose): kept when the policy says it, and its key was not said within the hour.
    pub fn offer(&mut self, item: Item, policy: &Policy, now: Instant) {
        if !policy.says(item.network, item.severity) {
            return;
        }
        if self.keys.get(&item.key).is_some_and(|t| now.duration_since(*t) < KEY_AGAIN) || self.waiting.iter().any(|w| w.key == item.key) {
            return;
        }
        self.waiting.push_back(item);
    }

    /// The sentence to say now, when the session is at a pause (`open`). Beyond the cap the alerts are folded into one sentence.
    pub fn next(&mut self, open: bool, network_cap: usize, now: Instant) -> Option<String> {
        if !open {
            return None;
        }
        self.network.prune(now);
        self.other.prune(now);
        while let Some(item) = self.waiting.pop_front() {
            let (lane, cap) = if item.network { (&mut self.network, network_cap.max(1)) } else { (&mut self.other, OTHER_CAP) };
            if lane.said.len() < cap {
                lane.said.push_back(now);
                self.keys.insert(item.key.clone(), now);
                return Some(item.sentence);
            }
            lane.folded += 1;
        }
        for (lane, network) in [(&mut self.network, true), (&mut self.other, false)] {
            if lane.folded == 0 {
                continue;
            }
            let n = std::mem::take(&mut lane.folded);
            // One "and N more" per window; what comes after it in the window is on the page only.
            if lane.fold_said.is_some_and(|t| now.duration_since(t) < WINDOW) {
                continue;
            }
            lane.fold_said = Some(now);
            return Some(fold(n, network));
        }
        None
    }
}

/// The sentence for the alerts beyond the cap.
pub fn fold(n: usize, network: bool) -> String {
    let (what, place) = if network { ("network alert", "the Network page") } else { ("alert", "Alerts") };
    let s = if n == 1 { "" } else { "s" };
    let are = if n == 1 { "It is" } else { "They are" };
    format!("And {n} more {what}{s}. {are} on {place}.")
}

/// Text of the network inside a sentence: one line, no hidden characters, no double quotes, cut.
pub fn quoted(text: &str) -> String {
    format!("\"{}\"", clean::line(text, QUOTED))
}

/// What a network alert is about, for its sentence: the device's address and name, and the DNS name of a pool alert.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub ip: Option<String>,
    pub name: String,
    pub dns: String,
}

/// The fixed sentence of an alert (S-24). Pure.
pub fn sentence(rule: &str, title: &str, network: bool, about: &About) -> String {
    if !network {
        return format!("Alert: {}. It is in Alerts.", quoted(title));
    }
    let page = "It is on the Network page.";
    let device = || {
        let name = if about.name.trim().is_empty() { "unknown".to_string() } else { about.name.clone() };
        let at = about.ip.as_deref().filter(|ip| ip.parse::<std::net::IpAddr>().is_ok()).map(|ip| format!(" at {ip}")).unwrap_or_default();
        format!("device {}{at}", quoted(&name))
    };
    match rule {
        "guard-mining-port" => format!("Network alert: {} is talking to a mining port. {page}", device()),
        "guard-pool-dns" if !about.dns.is_empty() => format!("Network alert: {} is talking to a mining pool, {}. {page}", device(), quoted(&about.dns)),
        "guard-pool-dns" => format!("Network alert: {} is talking to a mining pool. {page}", device()),
        "guard-upload-new-dest" => format!("Network alert: {} sent a large upload to a new place. {page}", device()),
        "guard-block-leak" => format!("Network alert: traffic is still seen to a blocked address. {page}"),
        "guard-containment-missing" => format!("Network alert: the router's KAgent rule is missing or off, so blocks cut nothing. {page}"),
        _ => format!("Network alert: {}. {page}", quoted(title)),
    }
}

/// The policy of now, from the settings.
pub fn policy(st: &AppState) -> Policy {
    let s = st.settings.read().unwrap();
    let (network, network_cap) = crate::net::guard::settings::spoken(&s);
    let watchers = s.extra.get("watchers").and_then(|w| w.get("spoken")).and_then(serde_json::Value::as_bool).unwrap_or(false);
    Policy { network, network_cap, watchers, quiet_hours: st.alerts.quiet_now() }
}

/// The item of an alert of the daemon: its sentence built now, from the alert and the device list.
pub fn item_of(st: &AppState, alert: &Alert) -> Item {
    let network = crate::net::guard::view::is_network_rule(&alert.rule);
    let mut about = About::default();
    if network {
        if let Some(t) = crate::net::guard::owner::alert_targets(&st.net, &alert.id) {
            about.ip = t["device"].as_str().map(String::from);
            about.name = t["deviceName"].as_str().unwrap_or("").to_string();
        }
        if alert.rule == "guard-pool-dns" {
            // The key is `pool:<device>:<name>`.
            about.dns = alert.dedupe_key.splitn(3, ':').nth(2).unwrap_or("").to_string();
        }
    }
    Item { key: alert.dedupe_key.clone(), network, severity: alert.severity, sentence: sentence(&alert.rule, &alert.title, network, &about) }
}

/// The open session's side: the queue and the task that fills it from the daemon's events.
pub struct AlertVoice {
    queue: Arc<Mutex<Queue>>,
    listener: tokio::task::JoinHandle<()>,
}

impl AlertVoice {
    pub fn start(st: Arc<AppState>) -> Arc<Self> {
        let queue = Arc::new(Mutex::new(Queue::default()));
        let mut events = st.events.subscribe();
        let q = queue.clone();
        let listener = crate::live::phone::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(AgentEvent::AlertRaised { alert }) => {
                        let Ok(alert) = serde_json::from_value::<Alert>(alert) else { continue };
                        let item = item_of(&st, &alert);
                        let policy = policy(&st);
                        q.lock().unwrap().offer(item, &policy, Instant::now());
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return,
                }
            }
        });
        Arc::new(Self { queue, listener })
    }

    /// The sentence to say now, when `open` (a pause, no call open, no question waiting).
    pub fn next_say(&self, st: &AppState, open: bool) -> Option<String> {
        let cap = policy(st).network_cap;
        self.queue.lock().unwrap().next(open, cap, Instant::now())
    }
}

impl Drop for AlertVoice {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

#[cfg(test)]
#[path = "alert_voice_tests.rs"]
mod tests;
