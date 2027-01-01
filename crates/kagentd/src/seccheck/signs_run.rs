//! The passes of the attack signs (security-checks.md section 19.1 G1, G3 and G4; security work): about every 5 minutes, only for
//! servers the owner switched on and proved, one connection at a time, an audit record before each, and a failure that ends in one
//! alert and a slower pace. The bytes of a log live in this function only.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::server_script::{SIGNS_ROWS, SIGNS_VERSION};
use super::settings::{Kind, Target};
use super::signs_alert::{hit, more, more_decoys};
use super::signs_class::Keys;
use super::signs_decoys::Decoys;
use super::signs_event::PathClass;
use super::signs_cursor::{Cursor, LOGINS_BEHIND, ROTATED, WEB_BEHIND, WEB_SHORT, WEB_SKIPPED};
use super::signs_lines::{self, Parsed, LINE_MAX};
use super::signs_read::{read, Read, Row};
use super::signs_store::{Record, Report};
use super::signs_window::Window;
use super::store::ProofState;
use super::SecCheck;
use crate::watch::{AlertManager, Hit, Severity};

pub const PASS_SECS: u64 = 300;
/// The wait for a server that keeps failing.
pub const BACKOFF_SECS: u64 = 3600;
pub const FAILURES_MAX: u32 = 3;
/// The id a pass holds its target's run slot with.
pub const SLOT: &str = "signs";
pub const UNREAD_RULE: &str = "srv-signs-unread";
pub const NEITHER: &str = "neither log could be read on the server";

pub const READ: &str = "the logs were read";
pub const PARTLY: &str = "not everything could be read";
/// A line stamped further ahead of the server's clock than this is not judged.
pub const AHEAD_SECS: u64 = 120;
pub const BEHIND: &str = "behind";
/// Said of a pass that did not read everything of a server with decoys.
pub const DECOY_MISSED: &str = "a request for a decoy path may be in what was not read";
pub const NOT_COMBINED: &str = "most lines of the web log are not in the combined format: those were not judged";
pub const PROXY: &str = "behind a proxy the log holds the proxy's address: web rules are off, but for decoy paths";

/// The wait between two looks for a due server: stretched while idle and on battery (footprint.md sections 4 and 7.3).
pub fn signs_wait() -> Duration {
    kagent_core::power::pace_idle(kagent_core::power::Consumer::ServerSigns, Duration::from_secs(PASS_SECS))
}

impl SecCheck {
    /// Forgets where the logs of every server that is not watched were read up to: switched on again, nothing written meanwhile is
    /// judged, and removes the decoys of a server the owner switched off. Called after each change of the settings and before each look.
    pub fn signs_prune(&self) {
        let config = self.config();
        // Decoys stay while the feature is off, and a section changed outside KAgent removes none (section 19.8 Y3).
        if !self.changed_outside() {
            let watched: Vec<&str> = config.signs.servers.iter().map(|s| s.target.as_str()).filter(|id| config.target(id).is_some()).collect();
            if let Err(e) = self.store.decoys_keep_only(&watched) {
                tracing::warn!("attack signs: the decoys of a server switched off could not be removed: {e}");
            }
        }
        self.stop_passes(|target| config.enabled && config.signs.server(target).is_some());
        let keep: Vec<&str> = if config.enabled { config.signs.servers.iter().map(|s| s.target.as_str()).collect() } else { Vec::new() };
        if let Err(e) = self.store.signs_keep_only(&keep) {
            tracing::warn!("attack signs: the positions could not be dropped: {e}");
        }
    }

    fn watches(&self, target: &str) -> bool {
        let config = self.config();
        config.enabled && config.signs.server(target).is_some()
    }
}

pub struct Signs {
    sec: Arc<SecCheck>,
    alerts: Arc<AlertManager>,
    keys: Keys,
    /// The windows by target. Held over a whole look, so there is never more than one connection of this feature.
    windows: tokio::sync::Mutex<HashMap<String, Window>>,
}

/// The parsed events of one pass, and the counts of the lines.
struct Lines<T> {
    events: Vec<T>,
    unparsed: u64,
    /// Whether most lines that say what format the log has could not be read. A line over `LINE_MAX` says nothing about that: its sender
    /// chooses its length.
    foreign: bool,
}

fn parsed<T>(bytes: &[u8], parse: impl Fn(&[u8]) -> Parsed<T>) -> Lines<T> {
    let (mut events, mut unparsed, mut short, mut bad) = (Vec::new(), 0, 0u64, 0u64);
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let says = line.len() <= LINE_MAX;
        short += u64::from(says);
        match parse(line) {
            Parsed::Event(e) => events.push(e),
            Parsed::Unparsed => {
                unparsed += 1;
                bad += u64::from(says);
            }
            Parsed::Other => {}
        }
    }
    Lines { events, unparsed, foreign: bad * 2 > short }
}

fn unread(target: &Target, why: &str) -> Hit {
    Hit {
        rule: UNREAD_RULE,
        key: format!("signs-unread:{}", target.id),
        severity: Severity::Info,
        title: format!("{}: the logs could not be read {FAILURES_MAX} times in a row", target.label),
        cause: why.to_string(),
        evidence: "KAgent now tries once an hour.".into(),
        proposal: String::new(),
        threshold: None,
        cooldown: Duration::from_secs(BACKOFF_SECS),
    }
}

/// One of the two logs, read before, is lost while the other is still read. `name` and `log` are fixed words.
fn row_lost(target: &Target, name: &str, log: &str, why: &str) -> Hit {
    let mut hit = unread(target, why);
    hit.key = format!("signs-unread:{}:{name}", target.id);
    hit.title = format!("{}: the {log} could not be read {FAILURES_MAX} times in a row", target.label);
    hit.evidence = "The other log is still read.".into();
    hit
}

impl Signs {
    pub fn new(sec: Arc<SecCheck>, alerts: Arc<AlertManager>) -> Arc<Self> {
        Arc::new(Self { sec, alerts, keys: Keys::default(), windows: Default::default() })
    }

    /// Every watched server that is due, one after another.
    pub async fn tick(&self) {
        let mut windows = self.windows.lock().await;
        self.sec.signs_prune();
        let config = self.sec.config();
        windows.retain(|id, _| config.enabled && config.signs.server(id).is_some());
        for server in &config.signs.servers {
            self.pass(&server.target, &mut windows).await;
        }
    }

    /// One server, when it is watched, proven, due and free.
    async fn pass(&self, id: &str, windows: &mut HashMap<String, Window>) {
        // Read again: the owner may have switched it off while another server was read.
        let config = self.sec.config();
        let (true, Some(_), Some(target)) = (config.enabled, config.signs.server(id), config.target(id)) else { return };
        if target.kind != Kind::Server {
            return;
        }
        let now = self.sec.now();
        // Without the decoys nothing is read: the position would move past a request for one.
        let (Ok(record), Ok(proof), Ok(decoys)) = (self.sec.store.signs_record(id), self.sec.store.proof(target), self.sec.store.decoys(id)) else {
            tracing::warn!("attack signs: the store could not be read");
            return;
        };
        let mut record = record.unwrap_or_default();
        let wait = if record.failures >= FAILURES_MAX { BACKOFF_SECS } else { PASS_SECS };
        // A time ahead of the clock is a clock that was set back: the server is due.
        if record.last.as_ref().is_some_and(|l| now >= l.at && now.abs_diff(l.at) < wait) || proof.state(now) != ProofState::Proven {
            return;
        }
        let Ok(slot) = self.sec.claim(id, SLOT) else { return };
        let rows: Vec<&str> = SIGNS_ROWS.iter().map(|r| r.0).collect();
        if self.sec.audit(json!({"phase": "signs", "target": id, "script": SIGNS_VERSION, "rows": rows, "at": now, "who": "schedule"})).is_err() {
            tracing::warn!("attack signs: the audit record could not be written, so nothing was read");
            return;
        }
        let seconds = u64::try_from(now).unwrap_or(0);
        let work = async {
            if let Err(refusal) = self.sec.server_reproved(target, &proof).await {
                return Some(Err(refusal.message));
            }
            // Switched off while the proof was read: nothing else is sent.
            if !self.sec.watches(id) {
                return None;
            }
            Some(read(&self.sec.deps.ssh, &target.value, &record.cursor, seconds).await.map_err(|gone| gone.why().to_string()))
        };
        // Switching off or removing the target drops the work, and with it the ssh child.
        let cancel = slot.token();
        let answer = tokio::select! { biased; _ = cancel.cancelled() => None, answer = work => answer };
        let Some(answer) = answer else { return };
        // Switched off while the server answered, by a way that stopped no pass (the settings changed outside): nothing of it counts.
        if !self.sec.watches(id) {
            return;
        }
        match answer {
            Err(why) => {
                record.failures = record.failures.saturating_add(1);
                record.last = Some(Report { at: now, state: why.clone(), ..Default::default() });
                if record.failures == FAILURES_MAX {
                    self.alerts.hit(unread(target, &why));
                }
            }
            Ok(answer) => self.judge(target, &answer, now, &decoys, &mut record, windows),
        }
        if let Err(e) = self.sec.store.signs_keep(id, &record) {
            tracing::warn!("attack signs: the position could not be kept: {e}");
        }
    }

    /// The answer into fields, the fields into the window, the window through the rules.
    fn judge(&self, target: &Target, answer: &Read, now: i64, decoys: &Decoys, record: &mut Record, windows: &mut HashMap<String, Window>) {
        let config = self.sec.config();
        let Some(server) = config.signs.server(&target.id) else { return };
        // A first pass starts with an empty window too.
        if record.cursor == Cursor::default() {
            windows.remove(&target.id);
        }
        let mut notes = Vec::new();
        let logins = record.cursor.take_logins(&answer.logins, answer.clock, &mut notes);
        let web = record.cursor.take_web(&answer.web, &mut notes);
        if !decoys.is_empty() && notes.iter().any(|n| n == ROTATED || n.ends_with(WEB_SKIPPED)) {
            notes.push(DECOY_MISSED.to_string());
        }
        let logins = parsed(&logins, |l| signs_lines::login(l, &self.keys));
        let web = parsed(&web, |l| signs_lines::web(l, &self.keys, decoys));
        let unparsed = logins.unparsed + web.unparsed;
        let (mut logins, foreign, mut web) = (logins.events, web.foreign, web.events);
        let read = logins.len() + web.len();
        let latest = answer.clock.saturating_add(AHEAD_SECS);
        logins.retain(|e| e.at <= latest);
        web.retain(|e| e.at <= latest);
        let ahead = read - logins.len() - web.len();
        if ahead > 0 {
            notes.push(format!("{ahead} lines were stamped ahead of the server's clock and were not judged"));
        }
        let neither = !matches!(answer.logins, Row::Said(_)) && !matches!(answer.web, Row::Said(_));
        let mut state = READ;
        if [&answer.logins, &answer.web].iter().any(|r| !matches!(r, Row::Said(_))) || notes.iter().any(|n| n == WEB_SHORT) {
            state = PARTLY;
        }
        if notes.iter().any(|n| n == WEB_BEHIND || n == LOGINS_BEHIND) {
            state = BEHIND;
        }
        if server.behind_proxy {
            web.retain(|e| e.class == PathClass::Decoy);
            notes.push(PROXY.to_string());
        } else if foreign {
            // What did parse is judged all the same.
            state = NOT_COMBINED;
        }
        if neither {
            // A pass that read nothing is a failed pass.
            state = NEITHER;
            record.failures = record.failures.saturating_add(1);
            if record.failures == FAILURES_MAX {
                self.alerts.hit(unread(target, NEITHER));
            }
        } else {
            record.failures = 0;
            let web_lost = record.web.lost(&answer.web);
            let logins_lost = record.logins.lost(&answer.logins);
            for (lost, name, log) in [(logins_lost, "auth", "login log"), (web_lost, "access", "web log")] {
                if lost {
                    let why = notes.iter().find(|n| n.contains(log)).map_or_else(|| format!("the {log} could not be read"), Clone::clone);
                    self.alerts.hit(row_lost(target, name, log, &why));
                }
            }
        }
        let judged = (logins.len() + web.len()) as u64;
        let window = windows.entry(target.id.clone()).or_default();
        window.add(logins, web);
        let trusted = config.signs.networks();
        for sign in window.judge(server.behind_proxy, &|a| trusted.iter().any(|n| n.holds(a)), now) {
            self.alerts.hit(hit(&sign, target));
        }
        if window.further_decoys > 0 {
            self.alerts.hit(more_decoys(window.further_decoys, target));
        }
        if window.further > 0 {
            self.alerts.hit(more(window.further, target));
        }
        if window.dropped > 0 {
            notes.push(format!("{} events were dropped for the limits: this is not a clean look", window.dropped));
        }
        record.last = Some(Report { at: now, state: state.to_string(), notes, judged, unparsed, dropped: window.dropped });
    }
}

/// The loop: the first look not before the periodic checks start, then one every `signs_wait`.
pub fn start(signs: Arc<Signs>, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut wait = crate::startup_order::delay("periodic");
        loop {
            tokio::select! { _ = tokio::time::sleep(wait) => {}, _ = cancel.cancelled() => return }
            tokio::select! { _ = signs.tick() => {}, _ = cancel.cancelled() => return }
            wait = signs_wait();
        }
    });
}
