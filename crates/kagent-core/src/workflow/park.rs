//! Park and continue (workflows.md section 13): a task whose worker ended on a usage limit waits for the reset instead of failing,
//! and goes on by itself (one timer per run, an injected clock), when the owner presses Continue, or never (Stop, Drop).

use std::sync::Arc;

use chrono::{DateTime, Duration, Local, Utc};
use tokio_util::sync::CancellationToken;

use super::engine::{Clock, Engine, EngineError};
use super::limit::LimitHit;
use super::model::{Park, Run, RunState, TaskState};
use crate::protocol::AgentEvent;

/// A task that hits a limit this many times is failed at the next one (workflows.md section 13.2).
pub const MAX_PARKS: u32 = 3;
/// The wake-up is this long after the reset (the reset is a minute's rounding at best).
pub const WAKE_AFTER_SECS: i64 = 60;
/// A wake-up later than this after the reset is the owner's to give (the daemon was off, the clock moved).
pub const LATE_MINUTES: i64 = 30;
/// What a task parked with no reset time says (the run page shows "parked until you continue").
pub const NO_RESET_LINE: &str = "parked: usage limit, no reset time known; press Continue when the limit is over";
/// What a worker is told after the owner raised its budget, or continued it after a stall.
pub const BUDGET_LINE: &str = "The owner raised your budget. Continue the task you were working on.";
pub const STALL_LINE: &str = "The owner continued the task after it stalled: it was making no progress. Continue the task you were working on, and change what you do if what you did was not working.";
/// What the resumed worker is told.
pub const RESET_LINE: &str = "Your usage limit has reset. Continue the task you were working on.";

/// `15:00` of today, or `Dec 5 15:00` of another day, in the machine's time.
pub fn when(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let (local, today) = (at.with_timezone(&Local), now.with_timezone(&Local));
    if local.date_naive() == today.date_naive() { local.format("%H:%M").to_string() } else { local.format("%b %-d %H:%M").to_string() }
}

impl Engine {
    /// The clock the engine reads (tests inject one).
    pub fn now(&self) -> DateTime<Utc> {
        (self.clock.lock().unwrap().clone())()
    }

    pub fn set_clock(&self, clock: Clock) {
        *self.clock.lock().unwrap() = clock;
    }

    /// A worker of `task` ended on `hit`: park the task (with a wake time when the reset is known), or fail it (too many parks). `false` when the run was
    /// stopped meanwhile.
    pub(super) fn park_task(&self, run_id: &str, task_id: &str, cancel: &CancellationToken, hit: &LimitHit) -> bool {
        let (now, auto) = (self.now(), self.config().continue_after_limit);
        let outcome = self.modify_if(run_id, Some(cancel), |run| {
            let t = run.task_mut(task_id)?;
            if !t.state.is_working() {
                return None;
            }
            let fail = |t: &mut super::model::Task, why: String| {
                t.state = TaskState::Failed;
                t.error = why;
                t.ended_at = Some(now);
            };
            if t.parks >= MAX_PARKS {
                fail(t, format!("usage limit again after {MAX_PARKS} parks: {}", hit.said));
                return Some(None);
            }
            // No reset time: parked all the same, with no wake time; only Continue (or Stop, Drop) moves it (section 13.2).
            t.parks += 1;
            t.parked.entry(super::choose::stage_role(t.state).word().to_string()).or_default().limit += 1;
            t.park = Some(Park { reason: hit.said.clone(), until: hit.until, since: now, stage: t.state, auto, hold: None });
            t.state = TaskState::Parked;
            Some(Some((t.title.clone(), hit.until)))
        });
        match outcome {
            Ok(Some(Some(Some((title, until))))) => {
                let text = match until {
                    Some(u) => format!("Task {task_id} \"{title}\" is parked until {}: {}", when(u, now), hit.said),
                    None => format!("Task {task_id} \"{title}\" is {NO_RESET_LINE}: {}", hit.said),
                };
                self.parked_notice(run_id, "warn", &text);
                true
            }
            Ok(Some(Some(None))) => {
                if let Some(t) = self.get(run_id).and_then(|r| r.task(task_id).cloned()) {
                    self.parked_notice(run_id, "error", &format!("Task {task_id} failed: {}", t.error));
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn parked_notice(&self, run_id: &str, level: &str, text: &str) {
        let Some(run) = self.get(run_id) else { return };
        let text = format!("Run \"{}\": {text}", run.title);
        self.agent.emit(AgentEvent::keyed_notice(level, text.clone(), format!("run:{run_id}:parked")));
        self.tell_origin(&run, &format!("[Run {run_id} \"{}\" parked] {}", run.title, crate::agent::children::cut(&text, 500)));
    }

    /// The tasks that wake by themselves, the first moment one does, and which are due now. Pure: the clock and the setting are
    /// arguments.
    pub(super) fn wake_plan(run: &Run, now: DateTime<Utc>, auto: bool) -> (Vec<String>, Option<DateTime<Utc>>) {
        let (mut due, mut next) = (Vec::new(), None::<DateTime<Utc>>);
        if !auto {
            return (due, next);
        }
        for t in run.tasks.iter().filter(|t| t.state == TaskState::Parked) {
            let Some(until) = t.park.as_ref().and_then(|p| p.until) else { continue };
            if now > until + Duration::minutes(LATE_MINUTES) {
                continue;
            }
            let at = until + Duration::seconds(WAKE_AFTER_SECS);
            if at <= now {
                due.push(t.id.clone());
            } else {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
        (due, next)
    }

    /// The driver's look at the parked tasks: those that are due go on; the time of the next wake-up, if any.
    pub(super) fn wake_due(&self, id: &str, cancel: &CancellationToken) -> Option<DateTime<Utc>> {
        let run = self.get(id)?;
        if run.tasks.iter().all(|t| t.state != TaskState::Parked) {
            return None;
        }
        let (due, next) = Self::wake_plan(&run, self.now(), self.config().continue_after_limit);
        if !due.is_empty() {
            self.resume_tasks(id, Some(cancel), &due, "the limit has reset");
        }
        next
    }

    /// Parked tasks `ids` go back to their stage now. How many.
    pub(super) fn resume_tasks(&self, id: &str, cancel: Option<&CancellationToken>, ids: &[String], why: &str) -> usize {
        let n = self
            .modify_if(id, cancel, |run| {
                let mut n = 0;
                for t in run.tasks.iter_mut().filter(|t| t.state == TaskState::Parked && ids.contains(&t.id)) {
                    let park = t.park.take();
                    // A task that waited for the owner at a hold is told so, not that a limit reset (workflows.md section 17.6).
                    match park.as_ref().and_then(|p| p.hold.as_ref()) {
                        Some(h) => t.resume_line = Some(if h.kind == super::budget::HoldKind::Stall { STALL_LINE.to_string() } else { BUDGET_LINE.to_string() }),
                        None => t.after_limit = true,
                    }
                    t.state = park.map_or(TaskState::Implementing, |p| p.stage);
                    n += 1;
                }
                if n > 0 && run.state == RunState::Parked {
                    run.state = RunState::Working;
                    run.reason = String::new();
                }
                n
            })
            .ok()
            .flatten()
            .unwrap_or(0);
        if n > 0 {
            self.parked_notice(id, "info", &format!("{n} task(s) go on: {why}"));
        }
        n
    }

    /// Nothing runs and a task is parked: the run is `parked`, with the reason that says until when.
    pub(super) fn settle_parked(&self, id: &str, cancel: &CancellationToken) {
        if self.get(id).is_none_or(|r| r.state != RunState::Working) {
            return;
        }
        let now = self.now();
        let _ = self.modify_if(id, Some(cancel), |run| {
            if run.state != RunState::Working {
                return;
            }
            run.state = RunState::Parked;
            let hold = run.tasks.iter().find_map(|t| t.park.as_ref().filter(|_| t.state == TaskState::Parked).and_then(|p| p.hold.clone()));
            run.reason = match (run.earliest_park(), hold) {
                (Some(t), _) => format!("a usage limit: continues at {}", when(t, now)),
                (None, Some(h)) => format!("waiting for you: {}", h.reason()),
                (None, None) => "a usage limit: no reset time known; press Continue".into(),
            };
        });
    }

    /// The owner's Continue on a parked run (`only`: one task): the parked tasks go on now.
    pub fn continue_parked(self: &Arc<Self>, id: &str, only: Option<&str>) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let run = cell.run.lock().unwrap().clone();
        if !matches!(run.state, RunState::Working | RunState::Parked) {
            return Err(EngineError::Conflict(format!("the run is {}: continue it first", run.state.word())));
        }
        // A run parked for its planner plans again (workflows.md section 13.13).
        if run.planner_park.is_some() {
            if only.is_some() {
                return Err(EngineError::Conflict("the run waits for its planner, not for a task".into()));
            }
            self.resume_planner(id, None, "continued by the owner");
            self.spawn_driver(id);
            cell.wake.notify_one();
            return Ok(self.get(id).expect("the run exists"));
        }
        // A task that waits at a budget is not continued: raising it, another model or stopping are the owner's choices (section 17.6).
        let at_budget = |t: &super::model::Task| t.park.as_ref().and_then(|p| p.hold.as_ref()).is_some_and(|h| h.kind == super::budget::HoldKind::Budget);
        if let Some(t) = only.and_then(|o| run.task(o)).filter(|t| t.state == TaskState::Parked && at_budget(t)) {
            return Err(EngineError::Conflict(format!("task {} stopped at its budget: raise the budget, pick another model, or stop it", t.id)));
        }
        let ids: Vec<String> = run.tasks.iter().filter(|t| t.state == TaskState::Parked && !at_budget(t) && only.is_none_or(|o| o == t.id)).map(|t| t.id.clone()).collect();
        if ids.is_empty() {
            return Err(EngineError::Conflict(match only {
                Some(t) => format!("task {t} is not parked"),
                None => "no task is parked".into(),
            }));
        }
        self.resume_tasks(id, None, &ids, "continued by the owner");
        self.spawn_driver(id);
        cell.wake.notify_one();
        Ok(self.get(id).expect("the run exists"))
    }
}
