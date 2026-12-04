//! The stall limit (workflows.md section 17.7): a task whose worker makes no progress for the minutes or the requests the definition gives, or
//! repeats one call, waits for the owner. Progress is read from what the engine really has: a commit in the task's worktree, a new edit, a
//! step of `report_progress` finished, and for a worker that cannot change files a call it has not made before. A model's words are not progress.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};

use super::budget::{Hold, HoldKind, Scope, Stall};
use super::definition::Role;
use super::engine::Engine;
use super::model::{Run, StepStatus};

const MAX_SEEN: usize = 1000;

/// What the engine knows of the progress of the worker of one task (in memory; a new worker starts it again).
#[derive(Debug)]
pub(super) struct Watch {
    pub session: String,
    /// The last progress, or the start of the worker.
    last: DateTime<Utc>,
    /// Requests sent since the last progress.
    since: u64,
    last_call: Option<u64>,
    repeat: u64,
    seen: HashSet<u64>,
    head: Option<String>,
    worktree: Option<String>,
    can_change: bool,
    completed: usize,
}

impl Watch {
    fn progress(&mut self, now: DateTime<Utc>) {
        self.last = now;
        self.since = 0;
    }
}

/// The commit a worktree stands on, read from the repository's own files (no process): the ref of `HEAD`, or the commit it names.
pub fn head_of(worktree: &str) -> Option<String> {
    let dot = Path::new(worktree).join(".git");
    let git_dir = if dot.is_file() {
        let text = std::fs::read_to_string(&dot).ok()?;
        let dir = text.trim().strip_prefix("gitdir:")?.trim().to_string();
        let p = Path::new(&dir);
        if p.is_absolute() { p.to_path_buf() } else { Path::new(worktree).join(p) }
    } else {
        dot
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    let Some(name) = head.strip_prefix("ref:").map(str::trim) else { return Some(head.to_string()) };
    // Refs live in the common directory of a linked worktree.
    let common = std::fs::read_to_string(git_dir.join("commondir")).ok().map(|c| {
        let c = c.trim();
        if Path::new(c).is_absolute() { Path::new(c).to_path_buf() } else { git_dir.join(c) }
    });
    let sha = std::fs::read_to_string(common.as_deref().unwrap_or(&git_dir).join(name)).ok().map(|s| s.trim().to_string());
    Some(sha.unwrap_or_else(|| format!("ref {name}")))
}

fn stall_of(run: &Run) -> Stall {
    run.definition.budget.stall
}

impl Engine {
    /// A worker of `task` starts: its watch begins, when the definition has a stall limit.
    pub(super) fn stall_start(&self, run_id: &str, task: &str, session: &str) {
        let Some(run) = self.get(run_id).filter(|r| !stall_of(r).is_none()) else { return };
        let role = self.gate.live.lock().unwrap().get(session).map_or(Role::Implementer, |l| l.role);
        let worktree = run.task(task).and_then(|t| t.worktree.as_ref()).map(|w| w.path.clone());
        let completed = run.task(task).map_or(0, |t| t.progress.iter().filter(|s| s.status == StepStatus::Completed).count());
        let head = worktree.as_deref().and_then(head_of);
        let watch = Watch { session: session.to_string(), last: self.now(), since: 0, last_call: None, repeat: 0, seen: HashSet::new(), head, worktree, can_change: role == Role::Implementer, completed };
        self.gate.stall.lock().unwrap().insert((run_id.to_string(), task.to_string()), watch);
    }

    /// The worker is over: its watch goes.
    pub(super) fn stall_end(&self, session: &str) {
        self.gate.stall.lock().unwrap().retain(|_, w| w.session != session);
    }

    /// A tool call of a worker started (workflows.md section 17.7, signals 2 and 4, and the repeats).
    pub(super) fn call_made(self: &Arc<Self>, session: &str, _tool: &str, hash: u64, touched: Option<(String, bool)>) {
        let Some((run_id, task, worker)) = self.owner_of(session) else { return };
        let now = self.now();
        let repeats = {
            let mut all = self.gate.stall.lock().unwrap();
            let Some(w) = all.get_mut(&(run_id.clone(), task.clone())).filter(|w| w.session == worker) else { return };
            if w.last_call == Some(hash) {
                w.repeat += 1;
            } else {
                w.last_call = Some(hash);
                w.repeat = 1;
            }
            let changes = touched.as_ref().is_some_and(|(_, changed)| *changed);
            // A new edit by a worker that can change files, or a new call by one that cannot: the same call again is neither.
            let fresh = (changes || !w.can_change) && w.seen.len() < MAX_SEEN && w.seen.insert(hash);
            if fresh {
                w.progress(now);
            }
            w.repeat
        };
        // A coder cannot be refused a request: when its stream shows the loop, it is stopped (a subagent is refused at its next request).
        let coder = self.gate.live.lock().unwrap().get(&worker).is_some_and(|l| l.coder);
        let limit = self.get(&run_id).and_then(|r| stall_of(&r).repeats);
        if let Some(k) = limit.filter(|k| coder && repeats >= *k) {
            self.trip(&worker, Hold { kind: HoldKind::Stall, scope: Scope::Task, unit: "repeats".into(), used: repeats, limit: k, over: 0 });
        }
    }

    /// `report_progress` finished a step (signal 3).
    pub(super) fn stall_steps(&self, run_id: &str, task: &str, completed: usize) {
        let now = self.now();
        if let Some(w) = self.gate.stall.lock().unwrap().get_mut(&(run_id.to_string(), task.to_string())) {
            if completed > w.completed {
                w.progress(now);
            }
            w.completed = completed;
        }
    }

    /// Judge the watch of `task`: a commit is read first (signal 1). `count`: a request is about to be sent. `None` = not stalled.
    fn stalled(&self, run: &Run, task: &str, worker: &str, now: DateTime<Utc>, count: bool) -> Option<Hold> {
        let limits = stall_of(run);
        let mut all = self.gate.stall.lock().unwrap();
        let w = all.get_mut(&(run.id.clone(), task.to_string())).filter(|w| w.session == worker)?;
        // A worker that waits for an answer to its question is not judged: the clock starts again.
        if run.questions.iter().any(|q| q.task == task && q.answer.is_none()) {
            w.progress(now);
            return None;
        }
        if let Some(path) = w.worktree.as_deref() {
            let head = head_of(path);
            if head != w.head {
                w.head = head;
                w.progress(now);
            }
        }
        // The clock starts when the worker runs, not while it waits for a free place.
        let started = self.agent.child_of(&run.run_session, worker).and_then(|(v, _, _)| v.started_at);
        let from = started.map_or(w.last, |s| w.last.max(s));
        let hold = |unit: &str, used: u64, limit: u64| Hold { kind: HoldKind::Stall, scope: Scope::Task, unit: unit.into(), used, limit, over: 0 };
        if let Some(m) = limits.minutes.filter(|_| started.is_some()) {
            let elapsed = (now - from).num_seconds().max(0) as u64;
            if elapsed >= m * 60 {
                return Some(hold("minutes", elapsed / 60, m));
            }
        }
        if let Some(k) = limits.repeats.filter(|k| w.repeat >= *k) {
            return Some(hold("repeats", w.repeat, k));
        }
        if let Some(m) = limits.requests {
            if w.since >= m {
                return Some(hold("requests", w.since, m));
            }
            if count {
                w.since += 1;
            }
        }
        None
    }

    /// Before a request of a worker (the gate, section 17.3): the stall limit.
    pub(super) fn stall_gate(&self, run: &Run, task: &str, worker: &str, now: DateTime<Utc>) -> Option<Hold> {
        if stall_of(run).is_none() {
            return None;
        }
        self.stalled(run, task, worker, now, true)
    }

    /// The driver's look at the running workers of a run (section 17.7): one that stalled is stopped; the next moment one could is returned
    /// (the driver's one timer wakes then). `None` when no worker is watched for minutes.
    pub(super) fn stall_due(self: &Arc<Self>, id: &str) -> Option<DateTime<Utc>> {
        let run = self.get(id)?;
        let minutes = stall_of(&run).minutes?;
        let now = self.now();
        let watched: Vec<(String, String)> = self.gate.stall.lock().unwrap().iter().filter(|((r, _), _)| r == id).map(|((_, t), w)| (t.clone(), w.session.clone())).collect();
        let mut next: Option<DateTime<Utc>> = None;
        for (task, worker) in watched {
            if let Some(hold) = self.stalled(&run, &task, &worker, now, false) {
                self.trip(&worker, hold);
                continue;
            }
            let from = self.gate.stall.lock().unwrap().get(&(id.to_string(), task)).map(|w| w.last);
            if let Some(from) = from {
                let at = (from + Duration::minutes(minutes as i64)).max(now + Duration::seconds(1));
                next = Some(next.map_or(at, |x| x.min(at)));
            }
        }
        next
    }
}
