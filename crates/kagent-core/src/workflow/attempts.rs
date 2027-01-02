//! The attempts of a task and the usage counted against it (workflows.md sections 14 and 15): one automatic new attempt after a
//! transient failure of a subagent, the owner's Retry of a failed task, and what the workers of a run used.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::definition::{Definition, Role};
use super::engine::{Engine, EngineError};
use super::model::{Run, RunState, Task, TaskState};
use super::usage::Totals;
use crate::agent::children::{cut, REQUEST_TIMEOUT_PREFIX};
use crate::agent::notice::ErrorClass;
use crate::protocol::AgentEvent;

/// A task keeps at most this many attempts; the owner's Retry is refused beyond it.
pub const MAX_ATTEMPTS: usize = 20;
/// New attempts the engine starts by itself after the owner last decided about a task (workflows.md section 15.2).
pub const MAX_AUTO_RETRIES: u32 = 1;

/// One try at a task (workflows.md section 15.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub n: u32,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    /// `kind:profile` of the implementer (of the reviewer when there is none).
    pub worker: String,
    #[serde(default)]
    pub model: Option<String>,
    /// The engine started it by itself after a transient failure.
    #[serde(default)]
    pub auto: bool,
    /// `done`, `accepted`, `failed`, `dropped`, `stopped`, `paused`, `restarted`; none while it is open.
    #[serde(default)]
    pub outcome: Option<String>,
    /// The failure was one of the transient ones (15.2).
    #[serde(default)]
    pub transient: bool,
    /// Why it ended: text of the engine, or of a worker (data: cut, no control characters).
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub usage: Totals,
    /// The checks KAgent ran in this attempt (workflows.md section 16.5), at most 40.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<AttemptCheck>,
}

/// One check run of an attempt: which round, which check, how it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttemptCheck {
    pub round: u32,
    pub name: String,
    pub outcome: super::checks::CheckOutcome,
}

/// Text from a worker or a tool as one short line of data: control characters gone, cut to 300 characters.
pub fn clean(text: &str) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    cut(flat.trim(), 300).to_string()
}

/// Why a subagent's failure is transient, when it is (15.2): the provider could not be reached, or a request ran out of time. Read from the
/// engine's own error text; a key or a quota is tested first by `ErrorClass::of` and is never transient.
pub fn transient_reason(error: &str) -> Option<&'static str> {
    if error.starts_with(REQUEST_TIMEOUT_PREFIX) {
        return Some("a model request timed out");
    }
    (ErrorClass::of(error) == ErrorClass::Down).then_some("the provider could not be reached")
}

impl Task {
    pub fn has_open_attempt(&self) -> bool {
        self.attempts.last().is_some_and(|a| a.ended_at.is_none())
    }

    pub fn attempt_n(&self) -> u32 {
        self.attempts.last().map_or(0, |a| a.n)
    }

    pub fn open_attempt(&mut self, worker: String, model: Option<String>, auto: bool, now: DateTime<Utc>) {
        let n = self.attempt_n() + 1;
        self.attempts.push(Attempt { n, started_at: now, ended_at: None, worker, model, auto, outcome: None, transient: false, reason: String::new(), usage: Totals::default(), checks: Vec::new() });
    }

    /// End the open attempt, if there is one.
    pub fn close_attempt(&mut self, outcome: &str, reason: &str, transient: bool, now: DateTime<Utc>) {
        if let Some(a) = self.attempts.last_mut().filter(|a| a.ended_at.is_none()) {
            a.ended_at = Some(now);
            a.outcome = Some(outcome.to_string());
            a.reason = clean(reason);
            a.transient = transient;
        }
    }

    /// The stage a failed task goes back to (15.3), read from its rounds: to the reviewer only with a round the engine accepted. A blocked,
    /// unanswered or refused round has not passed what a round must pass, so the implementer goes on (section 31.3).
    pub fn retry_stage(&self, implementer: bool) -> TaskState {
        match self.rounds.last() {
            _ if !implementer => TaskState::InReview,
            None => TaskState::Implementing,
            Some(r) if r.accepted && r.verdict.is_none() => TaskState::InReview,
            Some(_) => TaskState::Changes,
        }
    }
}

/// The attempt label of a definition for a task: the implementer's worker (its member of a team, or the one the class picks), else the
/// reviewer's.
pub(super) fn label(def: &Definition, task: &Task) -> (String, Option<String>) {
    if let Some((w, model)) = def.worker_for(task) {
        return (super::scorecard::worker_word(w), model.map(str::to_string));
    }
    let step = def.step(Role::Reviewer);
    (step.and_then(|s| s.worker.as_ref()).map_or("none".to_string(), super::scorecard::worker_word), step.and_then(|s| s.model.clone()))
}

/// The model the owner picked for the role the attempt is labelled with (workflows.md section 17.6).
pub(super) fn picked(t: &Task, implementer: bool) -> Option<String> {
    let role = if implementer { Role::Implementer } else { Role::Reviewer };
    t.models.get(role.word()).cloned()
}

/// A task that ended closes its attempt (the one place that does it for the final states).
pub(super) fn sync_attempts(run: &mut Run, now: DateTime<Utc>) {
    for t in run.tasks.iter_mut().filter(|t| t.has_open_attempt()) {
        let (outcome, reason) = match t.state {
            TaskState::Done if t.accepted => ("accepted", "accepted by the owner".to_string()),
            TaskState::Done => ("done", String::new()),
            TaskState::Failed => ("failed", t.error.clone()),
            TaskState::Dropped => ("dropped", "dropped by the owner".to_string()),
            TaskState::Stopped => ("stopped", "stopped by the owner".to_string()),
            _ => continue,
        };
        t.close_attempt(outcome, &reason, false, now);
    }
}

/// Tasks that were blocked by a task that is working again are waiting again, down a chain (15.3).
fn unblock(run: &mut Run) {
    loop {
        let broken = |id: &str| run.task(id).is_none_or(|d| matches!(d.state, TaskState::Failed | TaskState::Dropped | TaskState::Blocked | TaskState::Stopped));
        let Some(id) = run.tasks.iter().find(|t| t.state == TaskState::Blocked && !t.depends_on.iter().any(|d| broken(d))).map(|t| t.id.clone()) else { return };
        if let Some(t) = run.task_mut(&id) {
            t.state = TaskState::Waiting;
            t.error.clear();
        }
    }
}

/// What `auto_retry` did.
pub(super) enum Retried {
    /// A new attempt opened; the task goes on in its stage.
    Again(u32),
    /// The task failed (a second transient failure, or too many attempts).
    Failed,
    /// The run was stopped or the task is not working any more.
    Gone,
}

impl Engine {
    /// A task about to get a worker has an open attempt. `true` when one was opened now (the caller reads the task again).
    pub(super) fn ensure_attempt(&self, run: &Run, task: &Task, cancel: &CancellationToken) -> bool {
        if !task.state.is_working() || task.has_open_attempt() {
            return false;
        }
        let (worker, model) = label(&run.definition, task);
        let (now, implementer) = (self.now(), run.definition.step(Role::Implementer).is_some());
        self.set_task(&run.id, &task.id, cancel, |t| {
            if t.state.is_working() && !t.has_open_attempt() {
                let model = picked(t, implementer).or(model);
                t.open_attempt(worker, model, false, now);
            }
        })
    }

    /// A worker of `task` failed in a transient way (15.2): one new attempt, else the task fails.
    pub(super) fn auto_retry(&self, run_id: &str, task_id: &str, cancel: &CancellationToken, why: &str, kind: &str) -> Retried {
        let now = self.now();
        let (worker, model) = self.get(run_id).map_or(("none".into(), None), |r| r.task(task_id).map_or(("none".into(), None), |t| label(&r.definition, t)));
        let implementer = self.get(run_id).is_some_and(|r| r.definition.step(Role::Implementer).is_some());
        let out = self.modify_if(run_id, Some(cancel), |run| {
            let t = run.task_mut(task_id)?;
            if !t.state.is_working() {
                return None;
            }
            let again = t.auto_retries >= MAX_AUTO_RETRIES;
            t.close_attempt("failed", &format!("{kind}: {why}"), true, now);
            if again || t.attempts.len() >= MAX_ATTEMPTS {
                t.state = TaskState::Failed;
                t.error = format!("{why} (the new attempt failed the same way)");
                t.ended_at = Some(now);
                return Some(Retried::Failed);
            }
            t.auto_retries += 1;
            let model = picked(t, implementer).or(model);
            t.open_attempt(worker, model, true, now);
            Some(Retried::Again(t.attempt_n()))
        });
        match out {
            Ok(Some(Some(r))) => {
                if let Retried::Again(n) = &r {
                    self.attempt_notice(run_id, &format!("Task {task_id} had a transient failure ({kind}): attempt {n} starts by itself, once."));
                }
                r
            }
            _ => Retried::Gone,
        }
    }

    fn attempt_notice(&self, run_id: &str, text: &str) {
        let Some(run) = self.get(run_id) else { return };
        self.agent.emit(AgentEvent::keyed_notice("warn", format!("Run \"{}\": {text}", run.title), format!("run:{run_id}:attempt")));
    }

    /// The owner's Retry of a failed task (15.3): a new attempt in the task's stage, its dependents unblocked, and a failed run reopens.
    pub async fn retry_task(self: &Arc<Self>, id: &str, task: &str) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let run = cell.run.lock().unwrap().clone();
        no_retry_of_a_replay(&run)?;
        super::flow::not_for_a_flow(&run, "a step is not retried; draw an edge for `failed` with max_rounds, or start the flow again")?;
        match run.state {
            RunState::Working | RunState::Parked | RunState::Failed => {}
            RunState::Paused => return Err(EngineError::Conflict("the run is paused: continue it first".into())),
            s => return Err(EngineError::Conflict(format!("the run is {}: only a failed task of a working or failed run can be retried", s.word()))),
        }
        let t = run.task(task).ok_or_else(|| EngineError::NotFound(format!("no task '{task}' in this run")))?;
        if t.state != TaskState::Failed {
            return Err(EngineError::Conflict(format!("task {task} is {}: only a failed task can be retried", t.state.word())));
        }
        if t.attempts.len() >= MAX_ATTEMPTS {
            return Err(EngineError::Conflict(format!("task {task} has {MAX_ATTEMPTS} attempts already")));
        }
        let reopen = run.state == RunState::Failed;
        if reopen {
            // The driver that ended the run leaves by itself; the new one must not find its flag.
            for _ in 0..500 {
                if !cell.driving.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            *cell.cancel.lock().unwrap() = CancellationToken::new();
        }
        let implementer = run.definition.step(Role::Implementer).is_some();
        self.modify(id, |run| {
            if let Some(t) = run.task_mut(task) {
                t.state = t.retry_stage(implementer);
                t.error.clear();
                t.ended_at = None;
                t.park = None;
                t.parks = 0;
                t.auto_retries = 0;
                t.after_limit = false;
            }
            unblock(run);
            if reopen {
                run.state = RunState::Working;
                run.reason = String::new();
                run.report.clear();
                run.stack.clear();
            }
        })?;
        self.spawn_driver(id);
        cell.wake.notify_one();
        Ok(self.get(id).expect("the run exists"))
    }

    /// The workers of a run that was working are gone: their attempts are cut off.
    pub(super) fn cut_attempts(run: &mut Run, outcome: &str, reason: &str, transient: bool, now: DateTime<Utc>) {
        for t in run.tasks.iter_mut().filter(|t| t.state.is_working()) {
            t.close_attempt(outcome, reason, transient, now);
        }
    }
}

/// A backtest has read its replay's result and removed its worktrees: the replay is not worked on again (section 32.4).
pub(super) fn no_retry_of_a_replay(run: &Run) -> Result<(), EngineError> {
    match &run.backtest {
        Some(_) => Err(EngineError::Conflict("a failed task of a backtest's replay is not retried: start a new backtest".into())),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unreachable_provider_and_a_timeout_are_transient() {
        for e in ["error sending request for url (http://x): connection refused", "dns error: failed to lookup address", "502 bad gateway", "request timed out", "the model did not answer in 300 s (a worker's request is limited)"] {
            assert!(transient_reason(e).is_some(), "{e}");
        }
        for e in ["401 unauthorized: invalid api key", "429 quota exceeded", "503 service unavailable, overloaded", "the model gave no answer (asked twice)", "the worker gave no answer", "the reviewer did not return a valid verdict: x", "a key was rejected: connection refused", "tool failed"] {
            assert!(transient_reason(e).is_none(), "{e}");
        }
    }

    #[test]
    fn text_from_a_worker_is_one_short_line() {
        let s = clean(&format!("a\nb\u{7}c{}", "x".repeat(400)));
        assert!(!s.contains('\n') && !s.contains('\u{7}') && s.chars().count() <= 303, "{s}");
    }

    #[test]
    fn a_failed_task_goes_back_to_the_stage_it_failed_in() {
        let mut t = Task::new("a", "a");
        assert_eq!((t.retry_stage(true), t.retry_stage(false)), (TaskState::Implementing, TaskState::InReview));
        t.rounds.push(super::super::model::Round::new(1, "r".into()));
        assert_eq!(t.retry_stage(true), TaskState::Changes, "a round that is not marked as accepted (blocked, unanswered) is never reviewed");
        t.rounds[0].accepted = true;
        assert_eq!(t.retry_stage(true), TaskState::InReview);
        t.rounds[0].verdict = Some(super::super::model::Verdict::Changes);
        assert_eq!(t.retry_stage(true), TaskState::Changes);
    }
}
