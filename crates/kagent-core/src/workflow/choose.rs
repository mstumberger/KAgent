//! What the owner decides about a task that waits at a budget or a stall (workflows.md section 17.6): raise the limit, or continue with
//! another model. (Stop is `Decision::Drop` and the run's Stop, 13.4.) Owner-only: nothing here is reachable by a tool or an agent route.

use std::sync::Arc;

use super::attempts::{label, MAX_ATTEMPTS};
use super::budget::{self, HoldKind, Limits, Scope, Unit, Used};
use super::definition::{valid_model_ref, Kind, Role};
use super::engine::{Engine, EngineError};
use super::model::{Run, RunState, TaskState};

/// The limits of a raise that are above what is used and above the limit now, or why not. `at` names the field in the message.
fn check_raise(run: &Run, task: &str, role: Role, scope: Scope, new: &Limits, live: (u64, u64)) -> Result<(), EngineError> {
    let bad = |m: String| Err(EngineError::Invalid(m));
    if new.is_none() {
        return bad("budget: set at least one of requests, tokens, minutes".into());
    }
    new.check("budget").map_err(EngineError::Invalid)?;
    let (mine, all) = budget::used_of(run, task, live.0, live.1);
    let (used, now_limits): (Used, Limits) = if scope == Scope::Run { (all, budget::run_limits(run)) } else { (mine, budget::task_limits(run, task, role)) };
    for unit in Unit::ALL {
        let Some(n) = new.get(unit) else { continue };
        if used.reached(unit, n, 0) {
            return bad(format!("budget.{}: {n} is not above what is used ({}): the task would stop again at once", unit.word(), used.in_unit(unit)));
        }
        if let Some(old) = now_limits.get(unit).filter(|old| n <= *old) {
            return bad(format!("budget.{}: {n} is not above the limit now ({old}): a raise goes up", unit.word()));
        }
    }
    Ok(())
}

fn o_of(step: Option<&super::definition::Step>) -> Option<&super::definition::WorkerRef> {
    step.and_then(|s| s.worker.as_ref())
}

/// The role whose worker a parked task goes back to.
pub(super) fn stage_role(stage: TaskState) -> Role {
    if stage == TaskState::InReview { Role::Reviewer } else { Role::Implementer }
}

impl Engine {
    fn live_pair(&self, run: &str, task: &str) -> (u64, u64) {
        let now = self.now();
        (self.live_seconds(run, Some(task), now), self.live_seconds(run, None, now))
    }

    /// The run must be one a decision can be made in.
    fn decidable(run: &Run) -> Result<(), EngineError> {
        match run.state {
            RunState::Working | RunState::Parked | RunState::Paused => Ok(()),
            s => Err(EngineError::Conflict(format!("the run is {}: only a working, parked or paused run can be decided", s.word()))),
        }
    }

    /// Raise (17.6): new absolute limits for the task or the whole run, stored on the run; the tasks parked at that budget go on.
    pub fn raise_budget(self: &Arc<Self>, id: &str, task: &str, scope: Scope, new: Limits) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let run = cell.run.lock().unwrap().clone();
        Self::decidable(&run)?;
        let t = run.task(task).ok_or_else(|| EngineError::NotFound(format!("no task '{task}' in this run")))?;
        let hold = Self::hold_of(t).filter(|h| h.kind == HoldKind::Budget).ok_or_else(|| EngineError::Conflict(format!("task {task} is not waiting at a budget")))?.clone();
        if hold.scope != scope {
            return Err(EngineError::Conflict(match hold.scope {
                Scope::Run => format!("task {task} stopped at the run's budget: raise the run's budget"),
                Scope::Task => format!("task {task} stopped at its own budget: raise the task's budget"),
            }));
        }
        let role = stage_role(t.park.as_ref().map_or(TaskState::Implementing, |p| p.stage));
        check_raise(&run, task, role, scope, &new, self.live_pair(id, task))?;
        self.modify(id, |run| match scope {
            Scope::Run => run.raised.run = new.or(run.raised.run),
            Scope::Task => {
                let old = run.raised.tasks.get(task).copied().unwrap_or_default();
                run.raised.tasks.insert(task.to_string(), new.or(old));
            }
        })?;
        let ids: Vec<String> = run
            .tasks
            .iter()
            .filter(|t| Self::hold_of(t).is_some_and(|h| h.kind == HoldKind::Budget && h.scope == scope) && (scope == Scope::Run || t.id == task))
            .map(|t| t.id.clone())
            .collect();
        self.resume_tasks(id, None, &ids, "the owner raised the budget");
        self.wake_driver(id, &cell);
        Ok(self.get(id).expect("the run exists"))
    }

    /// Continue with another model (17.6): a new attempt (H2) whose worker uses `model` from now on, for the role the task waits to run.
    pub fn switch_model(self: &Arc<Self>, id: &str, task: &str, model: &str, raise: Limits) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let run = cell.run.lock().unwrap().clone();
        Self::decidable(&run)?;
        let model = model.trim();
        if !valid_model_ref(model) {
            return Err(EngineError::Invalid(format!("model: '{model}' is not a model ref (<providerId>::<modelId>)")));
        }
        self.agent.model_usable(model).map_err(|why| EngineError::Invalid(format!("model: {model} cannot be used: {why}")))?;
        // A model the project's provider rule refuses is not a way on (workflows.md section 21).
        self.check_rule_for_model(&run, model)?;
        let t = run.task(task).ok_or_else(|| EngineError::NotFound(format!("no task '{task}' in this run")))?;
        let hold = Self::hold_of(t).ok_or_else(|| EngineError::Conflict(format!("task {task} is not waiting for you at a budget or a stall")))?.clone();
        let stage = t.park.as_ref().map_or(TaskState::Implementing, |p| p.stage);
        let role = stage_role(stage);
        let step = run.definition.step(role).ok_or_else(|| EngineError::Conflict(format!("the workflow has no {} step", role.word())))?;
        // The implementer is the worker the task's class picks (workflows.md section 19.3).
        let mine = if role == Role::Implementer { run.definition.implementer_for(t.class).map(|(w, _)| w) } else { step.worker.as_ref() };
        if mine.is_none_or(|w| w.kind != Kind::Subagent) {
            return Err(EngineError::Conflict(format!("the {} is a coding agent: it uses the model of its profile, so there is no other model to continue with", role.word())));
        }
        // A review by the same model as the implementation is not a review (section 2).
        let (other_role, other) = if role == Role::Reviewer { (Role::Implementer, run.definition.step(Role::Implementer)) } else { (Role::Reviewer, run.definition.step(Role::Reviewer)) };
        let (o_worker, o_step_model) = match other_role {
            Role::Implementer => run.definition.implementer_for(t.class).map_or((None, None), |(w, m)| (Some(w), m.map(str::to_string))),
            _ => (o_of(other), other.and_then(|o| o.model.clone())),
        };
        if let (Some(_), Some(me)) = (other, mine) {
            let o_model = t.models.get(other_role.word()).cloned().or(o_step_model);
            if o_worker.is_some_and(|w| w.kind == me.kind && w.profile == me.profile) && o_model.as_deref() == Some(model) {
                return Err(EngineError::Conflict("a review by the same model is not a review: pick a model other than the other role's".into()));
            }
        }
        if t.attempts.len() >= MAX_ATTEMPTS {
            return Err(EngineError::Conflict(format!("task {task} has {MAX_ATTEMPTS} attempts already")));
        }
        if hold.kind == HoldKind::Budget {
            if hold.scope == Scope::Run {
                return Err(EngineError::Conflict("task stopped at the run's budget: raise the run's budget first; another model does not make room".into()));
            }
            if raise.is_none() {
                return Err(EngineError::Conflict("the new attempt would be refused at its first request: raise the budget with it (requests, tokens or minutes)".into()));
            }
            check_raise(&run, task, role, Scope::Task, &raise, self.live_pair(id, task))?;
        }
        let (worker, _) = label(&run.definition, t.class);
        let (now, why, model_s) = (self.now(), hold.stopped_line(), model.to_string());
        self.modify(id, |run| {
            if !raise.is_none() {
                let old = run.raised.tasks.get(task).copied().unwrap_or_default();
                run.raised.tasks.insert(task.to_string(), raise.or(old));
            }
            let Some(t) = run.task_mut(task) else { return };
            t.close_attempt("budget", &format!("{why}, continued with {model_s}"), false, now);
            t.models.insert(role.word().to_string(), model_s.clone());
            t.open_attempt(worker, Some(model_s), false, now);
            t.state = t.park.take().map_or(stage, |p| p.stage);
            t.resume_line = None;
            t.after_limit = false;
            // A fresh worker: the attempt of the owner's decision starts a new session, whatever the old one was told.
            t.error.clear();
        })?;
        self.wake_driver(id, &cell);
        if run.state == RunState::Parked {
            let _ = self.modify(id, |r| {
                if r.state == RunState::Parked && !r.tasks.iter().any(|t| t.state == TaskState::Parked) {
                    r.state = RunState::Working;
                    r.reason = String::new();
                }
            });
        }
        Ok(self.get(id).expect("the run exists"))
    }

    /// Start the driver again (a paused run waits for its own Continue) and wake it.
    fn wake_driver(self: &Arc<Self>, id: &str, cell: &Arc<super::engine::Cell>) {
        if self.get(id).is_some_and(|r| matches!(r.state, RunState::Working | RunState::Parked)) {
            self.spawn_driver(id);
        }
        cell.wake.notify_one();
    }
}
