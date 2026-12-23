//! The went-off signals of a ticket's worker (tickets.md section 15.1): pure functions of a snapshot of the daemon's own record of the
//! worker and of the clock. Nothing the worker wrote is read: no text, no report, no step title. The words are fixed words, numbers and at
//! most one tool NAME (bounded, one line, plain characters).

use chrono::{DateTime, Duration, Utc};
use kagent_core::agent::children::live::ActionStatus;
use kagent_core::agent::children::{plain_tool_name, Pulse};
use serde::Serialize;

pub const WORKER_SILENT_MINUTES: i64 = 10;
/// The limit while the worker's last call has not ended: a build or a test is a long call.
pub const WORKER_SILENT_RUNNING_MINUTES: i64 = 30;
pub const WORKER_LOOP_CALLS: u64 = 5;
pub const WORKER_LOOP_ERRORS: u64 = 3;
pub const WORKER_IGNORED_MINUTES: i64 = 5;
pub const MAX_WORKER_PER_TICKET: usize = 4;
pub const MAX_WORKER_SIGNALS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerKind {
    Silent,
    Looping,
    OffScope,
    OverBudget,
    SteeredIgnored,
}

/// A live signal: not said once, not written down; it is there while the fact holds and the worker runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerSignal {
    pub key: String,
    /// The worker's session id (the worker pane opens it).
    pub worker: String,
    pub kind: WorkerKind,
    /// Fixed words and numbers, never a line of the worker's text.
    pub what: String,
    pub at: DateTime<Utc>,
    /// The worker is a coder (a program KAgent runs): looping, off scope and steered and ignored are not known for it (see `of_worker`).
    pub external: bool,
}

/// A limit of the task that its usage has reached: the unit's word, what is used, the limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub unit: &'static str,
    pub used: u64,
    pub limit: u64,
}

/// What the daemon recorded of one running worker of a ticket, copied (no lock is held while the rules look at it).
#[derive(Debug, Clone)]
pub struct Snap {
    pub key: String,
    pub session: String,
    pub pulse: Pulse,
    /// The paths the task's worker wrote that are outside the task's `files` (a count; none when the task has no `files`).
    pub outside: usize,
    pub reached: Option<Reached>,
}

fn minutes(d: Duration) -> i64 {
    d.num_minutes()
}

/// The signals of one worker at `now`, at most one of each kind. A worker that is not running has none.
///
/// A coder (`pulse.external`) writes its own stream, and KAgent has no record of its calls of its own. For it only two signals are known:
/// `over_budget` (KAgent's usage) and `silent` (the time of the last event KAgent saw arrive from its process, with the long limit
/// because a call that is running shows no events). Looping, off scope and steered and ignored are not known for it, never taken
/// from what the coder says.
pub fn of_worker(s: &Snap, now: DateTime<Utc>) -> Vec<WorkerSignal> {
    use kagent_core::agent::children::ChildStatus;
    let p = &s.pulse;
    if p.status != ChildStatus::Running {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut add = |kind: WorkerKind, what: String, at: DateTime<Utc>| out.push(WorkerSignal { key: s.key.clone(), worker: s.session.clone(), kind, what, at, external: p.external });
    let limit = if p.external || p.last_action.as_ref().is_some_and(|a| a.status == ActionStatus::Running) { WORKER_SILENT_RUNNING_MINUTES } else { WORKER_SILENT_MINUTES };
    if let Some(since) = p.active_at.or(p.started_at) {
        if now - since >= Duration::minutes(limit) {
            add(WorkerKind::Silent, format!("no activity for {} minutes", minutes(now - since)), since);
        }
    }
    if p.external {
        if let Some(r) = &s.reached {
            add(WorkerKind::OverBudget, format!("{} {} of {}", r.unit, r.used, r.limit), now);
        }
        return out;
    }
    let at = p.last_action.as_ref().map_or(now, |a| a.at);
    if p.same_call >= WORKER_LOOP_CALLS {
        add(WorkerKind::Looping, format!("the same call of {} {} times in a row", plain_tool_name(&p.same_call_tool), p.same_call), at);
    } else if p.same_error >= WORKER_LOOP_ERRORS {
        add(WorkerKind::Looping, format!("the same error of {} {} times in a row", plain_tool_name(&p.same_error_tool), p.same_error), at);
    }
    if s.outside > 0 {
        add(WorkerKind::OffScope, format!("wrote {} {} outside the task's files", s.outside, if s.outside == 1 { "file" } else { "files" }), at);
    }
    if let Some(r) = &s.reached {
        add(WorkerKind::OverBudget, format!("{} {} of {}", r.unit, r.used, r.limit), now);
    }
    if let Some(note) = p.steering.iter().max_by_key(|n| n.at) {
        // A step is a call of the worker that started or ended after the note (the record keeps the time of either).
        let stepped = p.last_action.as_ref().is_some_and(|a| a.at >= note.at);
        if now - note.at >= Duration::minutes(WORKER_IGNORED_MINUTES) && !stepped {
            add(WorkerKind::SteeredIgnored, format!("your note {} minutes ago: no step since", minutes(now - note.at)), note.at);
        }
    }
    out
}

/// The signals of every worker, newest first, within the caps.
pub fn of_workers(snaps: &[Snap], now: DateTime<Utc>) -> Vec<WorkerSignal> {
    let mut all: Vec<WorkerSignal> = Vec::new();
    for s in snaps {
        let have = all.iter().filter(|x| x.key == s.key).count();
        all.extend(of_worker(s, now).into_iter().take(MAX_WORKER_PER_TICKET.saturating_sub(have)));
    }
    all.sort_by(|a, b| b.at.cmp(&a.at).then(a.key.cmp(&b.key)));
    all.truncate(MAX_WORKER_SIGNALS);
    all
}
