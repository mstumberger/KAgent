//! One look at this PC (security-checks.md section 19.7 H1, H6 and H7; security work): only with the owner's switch on, about every
//! 5 minutes from the watcher's periodic checks. It alerts and does nothing else: no process is stopped, nothing is changed and nothing
//! is sent to any port.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::host_judge::{proxy_ca, Find};
use super::host_read::Root;
use super::host_tools::{tool_signs, TOOLS};
use super::signs_rules::{rule_of, HOST_MORE, HOST_MORE_SAYS, HOST_MORE_TITLE, HOST_STUCK, HOST_STUCK_SAYS, HOST_STUCK_TITLE};
use super::SecCheck;
use crate::watch::cadence::Cadence;
use crate::watch::{AlertManager, AlertStatus, Hit, Severity};

pub const PASS_SECS: u64 = 300;
/// New alerts of one pass; the rest is counted and told by a later one.
pub const ALERTS_MAX: usize = 3;
/// What stands is raised again after this long when it was acknowledged, as with the persistence watch.
const COOLDOWN: Duration = Duration::from_secs(24 * 3600);
/// More than the alerts that are kept.
const EVERY_ALERT: usize = 1000;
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
}

pub struct ThisPc {
    sec: Arc<SecCheck>,
    alerts: Arc<AlertManager>,
    root: Root,
    /// Since when the look that is going on has run.
    flight: Mutex<Option<Instant>>,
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

impl ThisPc {
    pub fn new(sec: Arc<SecCheck>, alerts: Arc<AlertManager>, root: Root) -> Arc<Self> {
        Arc::new(Self { sec, alerts, root, flight: Mutex::default() })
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
        let mut finds = proxy_ca(&seen, &self.sec.config().signs.trusted_programs);
        finds.extend(tool_signs(&seen, &self.root.loopback_ports(), &|pid| self.root.program_folder(pid)));
        // Switched off while it read: nothing of it counts.
        if !self.on() {
            return;
        }
        let report = HostReport { at: self.sec.now(), processes: seen.processes.len(), beyond: seen.beyond, unread: seen.unread, found: finds.len() };
        self.raise(finds);
        self.sec.keep_host_report(Some(report));
    }

    /// The highest first. An alert that already stands is kept current and takes no place of the cap.
    fn raise(&self, mut finds: Vec<Find>) {
        finds.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| (a.rule, &a.what).cmp(&(b.rule, &b.what))));
        let kept = self.alerts.list(false, EVERY_ALERT);
        let (mut new, mut further) = (0, 0);
        for find in &finds {
            let hit = hit(find);
            let stands = kept.iter().any(|a| a.dedupe_key == hit.key && a.status != AlertStatus::Resolved && a.severity >= hit.severity);
            if !stands {
                if new == ALERTS_MAX {
                    further += 1;
                    continue;
                }
                new += 1;
            }
            self.alerts.hit_standing(hit, &find.state);
        }
        if further > 0 {
            self.alerts.hit_standing(more(further), "");
        }
    }
}
