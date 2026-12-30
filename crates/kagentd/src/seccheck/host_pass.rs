//! One look at this PC (security-checks.md section 19.7 H1, H6 and H7; security work): only with the owner's switch on, about every
//! 5 minutes from the watcher's periodic checks. It alerts and does nothing else: no process is stopped, nothing is changed and nothing
//! is sent to any port.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::host_judge::{proxy_ca, Find};
use super::host_read::Root;
use super::host_tools::{tool_signs, TOOLS};
use super::signs_rules::{rule_of, HOST_BEYOND_SAYS, HOST_BEYOND_TITLE, HOST_MORE, HOST_MORE_SAYS, HOST_MORE_TITLE, HOST_STUCK, HOST_STUCK_SAYS, HOST_STUCK_TITLE};
use super::SecCheck;
use crate::watch::cadence::Cadence;
use crate::watch::{AlertManager, Hit, Severity};

pub const PASS_SECS: u64 = 300;
/// New alerts of one pass; the rest is counted and told by a later one.
pub const ALERTS_MAX: usize = 3;
/// What stands is raised again after this long when it was acknowledged, as with the persistence watch.
const COOLDOWN: Duration = Duration::from_secs(24 * 3600);
/// A look that is still going on after this is said to be stuck.
pub const STUCK_AFTER: Duration = Duration::from_secs(60);

/// The first look is one full period after `start`.
pub fn cadence(start: Instant) -> Cadence {
    let period = Duration::from_secs(PASS_SECS);
    Cadence::new(period, start + period)
}

/// What the page says of the last look: counts only, kept in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostReport {
    pub at: i64,
    pub processes: usize,
    /// Past the cap.
    pub beyond: usize,
    /// Environments of our own user that could not be read.
    pub unread: usize,
    pub found: usize,
    /// Certificate files past the cap.
    pub certs_skipped: usize,
}

pub struct ThisPc {
    sec: Arc<SecCheck>,
    alerts: Arc<AlertManager>,
    root: Root,
    /// Since when the look that is going on has run.
    flight: Mutex<Option<Instant>>,
    waiting: Mutex<Waiting>,
}

/// The finds that did not fit the cap yet, in memory only.
#[derive(Default)]
struct Waiting {
    pass: u64,
    /// By key: the pass that found it first.
    since: HashMap<String, u64>,
    /// The largest rest told since there was none.
    further: usize,
}

/// Ends the flight when the look ends, also by a panic.
struct Landing(Arc<ThisPc>);

impl Drop for Landing {
    fn drop(&mut self) {
        let mut flight = self.0.flight();
        *flight = None;
        self.0.sec.set_host_stuck(false);
    }
}

fn hit(find: &Find) -> Hit {
    let rule = rule_of(find.rule);
    Hit {
        rule: rule.id,
        key: format!("signs:{}:this-pc:{}", rule.id, find.what),
        severity: find.severity,
        title: rule.title.to_string(),
        cause: rule.says.to_string(),
        evidence: find.evidence.join("\n"),
        proposal: String::new(),
        threshold: None,
        cooldown: COOLDOWN,
    }
}

fn stuck() -> Hit {
    Hit {
        rule: HOST_STUCK,
        key: "signs-stuck:this-pc".into(),
        severity: Severity::Review,
        title: HOST_STUCK_TITLE.into(),
        cause: HOST_STUCK_SAYS.into(),
        evidence: String::new(),
        proposal: String::new(),
        threshold: None,
        cooldown: COOLDOWN,
    }
}

fn more(further: usize) -> Hit {
    Hit {
        rule: HOST_MORE,
        key: "signs-more:this-pc".into(),
        severity: Severity::Review,
        title: HOST_MORE_TITLE.into(),
        cause: HOST_MORE_SAYS.into(),
        evidence: format!("further finds: {further}"),
        proposal: String::new(),
        threshold: None,
        cooldown: COOLDOWN,
    }
}

/// Said apart from the cap: what was not looked at.
fn left_out(processes: usize) -> Hit {
    Hit {
        key: "signs-more:this-pc:processes".into(),
        severity: Severity::Info,
        title: HOST_BEYOND_TITLE.into(),
        cause: HOST_BEYOND_SAYS.into(),
        evidence: format!("processes left out: {processes}"),
        ..more(0)
    }
}

impl ThisPc {
    pub fn new(sec: Arc<SecCheck>, alerts: Arc<AlertManager>, root: Root) -> Arc<Self> {
        Arc::new(Self { sec, alerts, root, flight: Mutex::default(), waiting: Mutex::default() })
    }

    #[cfg(test)]
    pub fn root(&self) -> &Root {
        &self.root
    }

    fn on(&self) -> bool {
        let config = self.sec.config();
        config.enabled && config.signs.this_pc
    }

    fn flight(&self) -> MutexGuard<'_, Option<Instant>> {
        self.flight.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One round of the periodic checks: starts a look when one is due and none is going on. The look runs on a thread of its own that
    /// nothing joins, neither a round nor the shutdown.
    pub fn round(self: &Arc<Self>, now: Instant, due: &mut Cadence) {
        let mut flight = self.flight();
        if let Some(since) = *flight {
            if now.saturating_duration_since(since) >= STUCK_AFTER && !self.sec.host_stuck() && self.on() {
                self.sec.set_host_stuck(true);
                self.alerts.hit_standing(stuck(), "");
            }
            return;
        }
        if !due.due(now) {
            return;
        }
        *flight = Some(now);
        let landing = Landing(self.clone());
        let runtime = tokio::runtime::Handle::try_current().ok();
        let started = std::thread::Builder::new().name("kagent-this-pc".into()).spawn(move || {
            // An alert's push and hooks start tasks.
            let _entered = runtime.as_ref().map(|r| r.enter());
            landing.0.pass();
        });
        // Dropping the closure lands the flight, which takes the lock.
        drop(flight);
        if let Err(e) = started {
            tracing::warn!("signs on this PC: the thread could not be started: {e}");
        }
    }

    /// One look. With the switch off nothing is read.
    pub fn pass(&self) {
        if !self.on() {
            self.sec.keep_host_report(None);
            return;
        }
        let seen = self.root.processes(&TOOLS.map(|t| t.prefix));
        let (mut finds, certs_skipped) = proxy_ca(&seen, &self.sec.config().signs.trusted_programs, &self.root);
        finds.extend(tool_signs(&seen, &self.root.loopback_ports(), &|pid| self.root.program_folder(pid)));
        // Switched off while it read: nothing of it counts.
        if !self.on() {
            return;
        }
        let report = HostReport { at: self.sec.now(), processes: seen.processes.len(), beyond: seen.beyond, unread: seen.unread, found: finds.len(), certs_skipped };
        self.raise(finds);
        if seen.beyond > 0 {
            self.alerts.hit_standing(left_out(seen.beyond), "");
        }
        self.sec.keep_host_report(Some(report));
    }

    /// Every find whose alert would be new, or would open an acknowledged one again, takes a place of the cap; what only stands is kept
    /// current. Within a severity the one that waits longest goes first, so that newer finds cannot hold it back.
    fn raise(&self, finds: Vec<Find>) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        waiting.pass += 1;
        let pass = waiting.pass;
        let (mut new, mut since) = (Vec::new(), HashMap::new());
        for find in finds {
            let hit = hit(&find);
            if self.alerts.would_raise(&hit, &find.state) {
                let first = waiting.since.get(&hit.key).copied().unwrap_or(pass);
                since.insert(hit.key.clone(), first);
                new.push((first, find.state, hit));
            } else {
                self.alerts.hit_standing(hit, &find.state);
            }
        }
        new.sort_by(|a, b| b.2.severity.cmp(&a.2.severity).then(a.0.cmp(&b.0)).then_with(|| (a.2.rule, &a.2.key).cmp(&(b.2.rule, &b.2.key))));
        let further = new.len().saturating_sub(ALERTS_MAX);
        for (_, state, hit) in new.into_iter().take(ALERTS_MAX) {
            since.remove(&hit.key);
            self.alerts.hit_standing(hit, &state);
        }
        // What is gone waits no more.
        waiting.since = since;
        // The largest rest so far is the state: a grown one is told again, and one that only drains is not.
        waiting.further = if further == 0 { 0 } else { waiting.further.max(further) };
        if further > 0 {
            self.alerts.hit_standing(more(further), &waiting.further.to_string());
        }
    }
}
