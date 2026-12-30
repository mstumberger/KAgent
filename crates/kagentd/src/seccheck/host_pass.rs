//! One look at this PC (security-checks.md section 19.7 H1, H6 and H7; security work): only with the owner's switch on, about every
//! 5 minutes from the watcher's periodic checks. It alerts and does nothing else: no process is stopped, nothing is changed and nothing
//! is sent to any port.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::host_judge::{proxy_ca, Find};
use super::host_read::Root;
use super::host_tools::{tool_signs, TOOLS};
use super::signs_rules::{rule_of, HOST_MORE, HOST_MORE_SAYS, HOST_MORE_TITLE};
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
        Arc::new(Self { sec, alerts, root })
    }

    #[cfg(test)]
    pub fn root(&self) -> &Root {
        &self.root
    }

    fn on(&self) -> bool {
        let config = self.sec.config();
        config.enabled && config.signs.this_pc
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
