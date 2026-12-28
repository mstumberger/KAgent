//! The session review (factory flow part 7, factory.md section 9): KAgent looks at its own finished sessions and PROPOSES tickets for
//! what went wrong; the owner decides. Plain code finds what it can first (`detect.rs`, no tokens); only a session with a signal (or one
//! the owner asked for by name) is read by Claude Code as a `claude-plan` run on an excerpt the daemon made (`excerpt.rs`, `brief.rs`,
//! `run.rs`); its answer is checked by code (`findings.rs`). `decide.rs` is the owner's Accept, Drop and "Same as KA-n".

pub mod brief;
pub mod decide;
pub mod detect;
pub mod excerpt;
pub mod findings;
pub mod http;
mod run;
pub mod settings;
pub mod source;
pub mod store;

#[cfg(test)]
pub(crate) mod fixture;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_decide;
#[cfg(test)]
mod tests_detect;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, Weak};

use kagent_core::audit::remote;
use kagent_core::agent::Agent;
use kagent_core::session::last_turn::LastStatus;
use kagent_core::session::{SessionMeta, SessionOrigin};

use crate::settings::Settings;
use crate::tickets::desk::PLAN_PROFILE;
use crate::tickets::Tickets;
use findings::Finding;
use store::{Outcome, Report, SessionReport};

pub const OFF: &str = "the session review is off (review.enabled)";
pub const BUSY: &str = "a review is going on";
pub const CAP_REACHED: &str = "the day's cap of reviewed sessions is reached (review.sessionsPerDay): its signals are findings";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewError {
    /// 400.
    Invalid(String),
    /// 404.
    NotFound(String),
    /// 409.
    Conflict(String),
    /// 400 `not_ready`: the store refused the ticket of an Accept (factory.md section 3.3).
    NotReady(String),
    /// 500.
    Failed(String),
}

impl ReviewError {
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(m) | Self::NotFound(m) | Self::Conflict(m) | Self::NotReady(m) | Self::Failed(m) => m,
        }
    }
}

pub struct Review {
    pub(crate) agent: Arc<Agent>,
    pub(crate) tickets: Arc<Tickets>,
    settings: Arc<RwLock<Settings>>,
    pub(crate) files: store::Files,
    audit_log: PathBuf,
    redact: crate::coders::Redact,
    /// One review at a time: a second start is refused while this is set.
    running: AtomicBool,
    /// Accept, Drop and Join one at a time (a second Accept of the same finding is refused).
    pub(crate) decide_lock: std::sync::Mutex<()>,
    me: Weak<Review>,
    #[cfg(test)]
    pub(crate) day: std::sync::Mutex<Option<chrono::NaiveDate>>,
}

/// Clears the running flag when a review ends, however it ends.
struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Whether a review may read a session at all (factory.md section 9.1): why not, or `None`.
fn never(meta: &SessionMeta) -> Option<&'static str> {
    if meta.imported.is_some() {
        return Some("imported from another tool: never reviewed");
    }
    if matches!(meta.origin, SessionOrigin::Subagent | SessionOrigin::Run) {
        return Some("a part of other work (a subagent's, a coder's or a run's session): never reviewed alone");
    }
    match meta.last_turn.as_ref().map(|l| l.status) {
        None => Some("no turn ran in it"),
        Some(LastStatus::Running) => Some("a turn is still running: not finished"),
        _ => None,
    }
}

impl Review {
    pub fn new(agent: Arc<Agent>, tickets: Arc<Tickets>, settings: Arc<RwLock<Settings>>, dir: PathBuf, audit_log: PathBuf, redact: crate::coders::Redact) -> Arc<Self> {
        let review = Arc::new_cyclic(|me| Self { agent, tickets: tickets.clone(), settings, files: store::Files { dir }, audit_log, redact, running: AtomicBool::new(false), decide_lock: std::sync::Mutex::new(()), me: me.clone(), #[cfg(test)] day: std::sync::Mutex::new(None) });
        tickets.attach_review(&review);
        review
    }

    pub fn config(&self) -> settings::ReviewSection {
        self.settings.read().unwrap().review_config()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// The daemon's token redactor, then the secret scrubber: every text that leaves a session for a run, a finding or a ticket.
    pub fn redact(&self, text: &str) -> String {
        kagent_core::secrets::scrub(&(self.redact)(text))
    }

    pub(crate) fn today(&self) -> chrono::NaiveDate {
        #[cfg(test)]
        if let Some(d) = *self.day.lock().unwrap() {
            return d;
        }
        chrono::Local::now().date_naive()
    }

    /// Today's sessions (factory.md section 9.6): top-level, not imported, last changed today, not reviewed before; newest first.
    pub async fn todays_sessions(&self) -> Vec<String> {
        let today = self.today();
        self.sessions_between(today, today).await
    }

    /// The same sessions, last changed from `from` to `to` (local dates, both included): the week of the self queue (factory.md 10.2).
    pub async fn sessions_between(&self, from: chrono::NaiveDate, to: chrono::NaiveDate) -> Vec<String> {
        let reviewed = self.files.reviewed();
        let Ok(mut all) = self.agent.store().list().await else { return Vec::new() };
        all.retain(|m| (from..=to).contains(&m.updated_at.with_timezone(&chrono::Local).date_naive()) && !reviewed.contains_key(&m.id) && m.imported.is_none() && !matches!(m.origin, SessionOrigin::Subagent | SessionOrigin::Run));
        all.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        all.into_iter().map(|m| m.id).collect()
    }

    fn take(&self) -> Result<Running<'_>, ReviewError> {
        if !self.config().enabled {
            return Err(ReviewError::Conflict(OFF.into()));
        }
        self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| ReviewError::Conflict(BUSY.into()))?;
        Ok(Running(&self.running))
    }

    /// The owner's start (the button, the route, the tool): `sessions` or today's, at once; the review goes on in the daemon. The number of
    /// sessions it will read.
    pub async fn start(&self, sessions: Option<Vec<String>>, force: bool) -> Result<usize, ReviewError> {
        if !self.config().enabled {
            return Err(ReviewError::Conflict(OFF.into()));
        }
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err(ReviewError::Conflict(BUSY.into()));
        }
        let ids = match sessions {
            Some(ids) => ids,
            None => self.todays_sessions().await,
        };
        let n = ids.len();
        let Some(me) = self.me.upgrade() else {
            self.running.store(false, Ordering::SeqCst);
            return Err(ReviewError::Failed("the review is shutting down".into()));
        };
        // The runs of the review belong to the Paired device that asked for it (remote.md section 10.2).
        tokio::spawn(remote::scope(remote::current(), async move {
            let _flag = Running(&me.running);
            me.batch(ids, u32::MAX, force).await;
        }));
        Ok(n)
    }

    /// THE function part 8's schedule calls (factory.md section 9.6): review `sessions` in the order given, at most `budget` of them
    /// sent to Claude Code (and never more than the day's cap left); `force` sends a session with no signal too. Refused while another
    /// review goes on or when the review is off. The report when it is done.
    pub async fn review_sessions(&self, sessions: Vec<String>, budget: u32, force: bool) -> Result<Report, ReviewError> {
        let _flag = self.take()?;
        Ok(self.batch(sessions, budget, force).await)
    }

    async fn batch(&self, sessions: Vec<String>, budget: u32, force: bool) -> Report {
        let mut report = Report { started_at: chrono::Utc::now(), ended_at: None, sessions: Vec::new() };
        let _ = self.files.save_last(&report);
        let mut sent = 0u32;
        for id in sessions {
            if remote::is_out(&remote::current()) {
                break;
            }
            let row = self.one(&id, force, budget, &mut sent).await;
            report.sessions.push(row);
            let _ = self.files.save_last(&report);
        }
        report.ended_at = Some(chrono::Utc::now());
        if let Err(e) = self.files.save_last(&report) {
            tracing::warn!("the review's report was not written: {e}");
        }
        report
    }

    /// Review one session: the row of the report.
    async fn one(&self, id: &str, force: bool, budget: u32, sent: &mut u32) -> SessionReport {
        let skipped = |title: &str, reason: &str| SessionReport { id: id.into(), title: title.into(), outcome: Outcome::Skipped, findings: 0, dropped: 0, reason: reason.into() };
        let Ok(meta) = self.agent.store().meta(id).await else { return skipped("", "no such session") };
        let title = self.redact(&meta.title);
        if let Some(why) = never(&meta) {
            return skipped(&title, why);
        }
        if self.files.reviewed().contains_key(id) {
            return skipped(&title, "reviewed before: its findings are there");
        }
        // A project whose rule refuses the coder: nothing of it is read or sent (routes.md section 12).
        if let Some(why) = meta.project.as_deref().and_then(|p| self.agent.rule_refuses_coder(p, PLAN_PROFILE)) {
            return skipped(&title, &format!("not sent: {why}"));
        }
        let red = |t: &str| self.redact(t);
        let src = match source::load(self.agent.store(), &self.audit_log, id).await {
            Ok(s) => source::redacted(s, &red),
            Err(e) => return skipped(&title, &format!("cannot be read: {e}")),
        };
        let signals = detect::signals(&src);
        if signals.is_empty() && !force {
            if let Err(e) = self.files.mark_reviewed(id) {
                tracing::warn!(id, "the review was not noted: {e}");
            }
            return SessionReport { id: id.into(), title, outcome: Outcome::Clean, findings: 0, dropped: 0, reason: String::new() };
        }
        let excerpt = excerpt::make(&src, &signals, &red, excerpt::CAP);
        let code: Vec<Finding> = signals.iter().map(|s| findings::from_signal(s, id, &title, &excerpt)).collect();
        let cfg = self.config();
        let today = self.today();
        let why_not = if !cfg.enabled {
            Some(OFF.to_string())
        } else if self.files.count(today) >= cfg.sessions_per_day {
            Some(CAP_REACHED.to_string())
        } else if *sent >= budget {
            Some("the budget of this review is used: its signals are findings".to_string())
        } else {
            None
        };
        let (all, dropped, outcome, reason) = match why_not {
            Some(why) => (code, 0, Outcome::Signals, why),
            None => match self.launch(&title, brief::job(&meta, &title, &signals, &excerpt)).await {
                Err(why) => (code, 0, Outcome::Signals, format!("the run could not start: {why}")),
                Ok((session, run)) => {
                    *sent += 1;
                    if let Err(e) = self.files.add_count(today) {
                        tracing::warn!("the day's count of reviews was not written: {e}");
                    }
                    match self.wait(&session, &run).await {
                        run::Ended::Answer(text) => {
                            let (claude, dropped) = findings::parse(&text, id, &title, &excerpt, &red);
                            if let Err(e) = self.files.mark_reviewed(id) {
                                tracing::warn!(id, "the review was not noted: {e}");
                            }
                            (findings::merge(code, claude), dropped, Outcome::Reviewed, String::new())
                        }
                        run::Ended::Failed(why) => (code, 0, Outcome::Signals, why),
                    }
                }
            },
        };
        let added = self.keep(all);
        SessionReport { id: id.into(), title, outcome, findings: added, dropped, reason }
    }

    /// Store the findings whose cause is not in the store yet (in any state); how many were added.
    fn keep(&self, new: Vec<Finding>) -> usize {
        let _guard = self.decide_lock.lock().unwrap();
        let mut all = self.files.findings();
        let mut added = 0;
        for mut f in new {
            if all.iter().any(|x| x.cause == f.cause) {
                continue;
            }
            f.title = self.redact(&f.title);
            f.happened = self.redact(&f.happened);
            f.ticket.title = self.redact(&f.ticket.title);
            f.ticket.done_when = f.ticket.done_when.iter().map(|l| self.redact(l)).collect();
            for e in &mut f.evidence {
                e.quote = self.redact(&e.quote);
            }
            all.push(f);
            added += 1;
        }
        if let Err(e) = self.files.save_findings(all) {
            tracing::warn!("the findings were not written: {e}");
            return 0;
        }
        added
    }
}
