//! What the owner and the daemon do to a run once it exists (workflows.md sections 3.3 and 3.4): stop, pause, continue, the
//! plan's approval and rejection, the decision about a task, the keys of its tickets.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::engine::{Decision, Engine, EngineError, TaskEdit, MAX_REJECTIONS};
use super::class::{ClassBy, TaskClass};
use super::model::{PlanDoc, Run, RunState, Task, TaskState};

impl Engine {
    /// Stop a run for good: workers are cancelled, tasks that were not finished are `stopped`.
    pub async fn stop_run(&self, id: &str) -> Result<Run, EngineError> {
        self.stop_run_for(id, "stopped by the owner").await
    }

    /// With it, the run a flow's node started.
    pub(super) async fn stop_run_for(&self, id: &str, why: &str) -> Result<Run, EngineError> {
        let sub = self.get(id).and_then(|run| self.open_sub(&run));
        let run = Box::pin(self.stop_one(id, why)).await?;
        if let Some(sub) = sub {
            let _ = Box::pin(self.stop_one(&sub.id, "the flow that started it was stopped")).await;
        }
        Ok(run)
    }

    pub(super) async fn stop_one(&self, id: &str, why: &str) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        if cell.run.lock().unwrap().state.is_final() {
            return Err(EngineError::Conflict("the run has ended already".into()));
        }
        cell.cancel.lock().unwrap().cancel();
        self.modify(id, |run| {
            run.state = RunState::Stopped;
            run.reason = why.into();
            run.planner_park = None;
            for t in run.tasks.iter_mut().filter(|t| matches!(t.state, TaskState::Waiting | TaskState::Implementing | TaskState::InReview | TaskState::Changes | TaskState::Parked | TaskState::Joining | TaskState::NeedsOwner)) {
                Engine::stopped_note(t);
                t.state = TaskState::Stopped;
                t.ended_at = Some(Utc::now());
            }
        })?;
        self.cancel_workers(id).await;
        cell.wake.notify_one();
        Ok(self.get(id).expect("the run exists"))
    }

    /// Cancel every worker of the run that is still running.
    pub(super) async fn cancel_workers(&self, id: &str) {
        let Some(run) = self.get(id) else { return };
        let sessions: Vec<String> = self.workers.lock().unwrap().iter().filter(|(_, (r, _))| r == id).map(|(s, _)| s.clone()).collect();
        for s in sessions {
            let _ = self.agent.cancel_child(&run.run_session, &s).await;
        }
    }

    /// Pause (workflows.md section 3.4): the workers are cancelled, the tasks keep their states.
    /// With it, the run a flow's node started; one that is parked cannot be paused, and so neither can its flow.
    pub async fn pause_run(&self, id: &str) -> Result<Run, EngineError> {
        let sub = self.get(id).and_then(|run| self.open_sub(&run));
        if let Some(sub) = sub.as_ref().filter(|s| s.state == RunState::Parked) {
            return Err(EngineError::Conflict(format!("the run {} it waits for is parked and cannot be paused: stop it, or continue it now", sub.id)));
        }
        let run = Box::pin(self.pause_one(id)).await?;
        if let Some(sub) = sub {
            // One that waits for the owner has nothing to pause.
            let _ = Box::pin(self.pause_one(&sub.id)).await;
        }
        Ok(run)
    }

    pub(super) async fn pause_one(&self, id: &str) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let state = cell.run.lock().unwrap().state;
        if !matches!(state, RunState::Planning | RunState::Working) {
            let hint = if state == RunState::Parked { ": stop it, or continue it now" } else { "" };
            return Err(EngineError::Conflict(format!("a run that is {} cannot be paused{hint}", state.word())));
        }
        cell.cancel.lock().unwrap().cancel();
        let now = self.now();
        self.modify(id, |run| {
            run.state = RunState::Paused;
            run.reason = "paused by the owner".into();
            Engine::cut_attempts(run, "paused", "paused by the owner", false, now);
        })?;
        self.cancel_workers(id).await;
        cell.wake.notify_one();
        Ok(self.get(id).expect("the run exists"))
    }

    /// Continue a paused run: the interrupted stage of each task starts again with a new worker.
    pub async fn continue_run(self: &Arc<Self>, id: &str) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        if cell.run.lock().unwrap().state == RunState::Parked {
            return self.continue_parked(id, None);
        }
        if cell.run.lock().unwrap().state != RunState::Paused {
            return Err(EngineError::Conflict("only a paused run can continue".into()));
        }
        // The driver that was cancelled leaves by itself; the new one must not find the old one's flag.
        for _ in 0..500 {
            if !cell.driving.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        *cell.cancel.lock().unwrap() = CancellationToken::new();
        self.modify(id, |run| {
            run.state = if run.tasks.is_empty() && run.flow.is_none() { RunState::Planning } else { RunState::Working };
            run.reason = String::new();
        })?;
        self.spawn_driver(id);
        Ok(self.get(id).expect("the run exists"))
    }

    /// The owner approves the plan, perhaps edited: `edits` is the new list of tasks in order with their titles (a task left
    /// out is removed).
    pub fn approve_plan(self: &Arc<Self>, id: &str, edits: Option<Vec<TaskEdit>>) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        let run = cell.run.lock().unwrap().clone();
        if run.state != RunState::AwaitingApproval {
            return Err(EngineError::Conflict(format!("the run is {}, there is no plan to approve", run.state.word())));
        }
        if edits.is_some() {
            self.heard(id)?;
        }
        let mut tasks = match edits {
            None => run.tasks.clone(),
            Some(edits) => {
                let mut tasks = apply_edits(&run.tasks, &edits)?;
                assign_edits(&run.definition, &mut tasks, &edits)?;
                tasks
            }
        };
        // A team's plan is approved only when every task's member can run and another member can review it (workflows.md section 26.3).
        let problems = self.team_problems(&Run { tasks: tasks.clone(), ..run.clone() });
        if !problems.is_empty() {
            return Err(EngineError::Conflict(format!("the team cannot build this plan: {}", problems.join("; "))));
        }
        // The project's provider rule (workflows.md section 21): no task's worker may be one it refuses.
        self.check_rule_at_gate(&Run { tasks: tasks.clone(), ..run.clone() })?;
        // Approving fixes every task's class: nothing changes it afterwards (workflows.md section 19.4).
        tasks.iter_mut().for_each(|t| t.class_fixed = true);
        let plan = PlanDoc { summary: run.plan_summary.clone(), tasks: tasks.clone() };
        if let Err(e) = self.store.save_plan(id, &plan) {
            tracing::warn!(run = id, "the plan could not be saved: {e}");
        }
        self.modify(id, |run| {
            run.tasks = tasks;
            run.state = RunState::Working;
            run.reason = String::new();
        })?;
        self.spawn_driver(id);
        Ok(self.get(id).expect("the run exists"))
    }

    /// The owner rejects the plan with a reason: the planner makes a new one (at most `MAX_REJECTIONS` times).
    pub fn reject_plan(self: &Arc<Self>, id: &str, reason: &str) -> Result<Run, EngineError> {
        let reason = reason.trim();
        if reason.is_empty() || reason.chars().count() > 2000 {
            return Err(EngineError::Invalid("reason: 1 to 2000 characters, so the planner knows what to change".into()));
        }
        let cell = self.cell(id)?;
        if cell.run.lock().unwrap().state != RunState::AwaitingApproval {
            return Err(EngineError::Conflict("there is no plan to reject".into()));
        }
        self.heard(id)?;
        let stop = self.modify(id, |run| {
            run.rejections += 1;
            if run.rejections >= MAX_REJECTIONS {
                run.state = RunState::Stopped;
                run.reason = format!("plan rejected {MAX_REJECTIONS} times");
                true
            } else {
                run.state = RunState::Planning;
                run.feedback = Some(reason.to_string());
                run.tasks.clear();
                false
            }
        })?;
        if !stop {
            *cell.cancel.lock().unwrap() = CancellationToken::new();
            self.spawn_driver(id);
        }
        Ok(self.get(id).expect("the run exists"))
    }

    /// What the owner decides about a task that needs him (workflows.md section 3.3).
    /// Accept looks at the protected paths first and is refused once for changes the owner was not told of (section 31.3).
    pub async fn decide(&self, id: &str, task: &str, choice: Decision) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        super::flow::not_for_a_flow(&cell.run.lock().unwrap(), "its steps have no rounds to decide about; stop the run to end it")?;
        let before = {
            let run = cell.run.lock().unwrap();
            if !matches!(run.state, RunState::Working | RunState::Parked) {
                return Err(EngineError::Conflict(format!("the run is {}: continue it first", run.state.word())));
            }
            match run.task(task) {
                None => return Err(EngineError::NotFound(format!("no task '{task}' in this run"))),
                Some(t) if t.state == TaskState::Parked && choice != Decision::Drop && Engine::hold_of(t).is_some() => return Err(EngineError::Conflict(format!("task {task} waits for you ({}): raise it, pick another model, continue it or drop it", Engine::hold_of(t).map(|h| h.reason()).unwrap_or_default()))),
                Some(t) if t.state == TaskState::Parked && choice != Decision::Drop => return Err(EngineError::Conflict(format!("task {task} is parked for a usage limit: continue it, or drop it"))),
                Some(t) if t.state == TaskState::Parked => t.state,
                Some(t) if t.state != TaskState::NeedsOwner => return Err(EngineError::Conflict(format!("task {task} is {}, it does not need a decision", t.state.word()))),
                Some(t) => t.state,
            }
        };
        let changed = if choice == Decision::Accept { self.protect_accept(id, task).await? } else { Default::default() };
        let applied = self.modify(id, |run| {
            let working = matches!(run.state, RunState::Working | RunState::Parked);
            // Decided or stopped meanwhile.
            let Some(t) = run.task_mut(task).filter(|t| working && t.state == before) else { return false };
            let shared = t.worktree.is_none();
            match choice {
                Decision::MoreRound => {
                    t.extra_rounds += 1;
                    t.round += 1;
                    t.state = TaskState::Changes;
                }
                Decision::Accept => {
                    t.state = TaskState::Done;
                    t.accepted = true;
                    t.ended_at = Some(Utc::now());
                }
                Decision::Drop => {
                    Engine::stopped_note(t);
                    t.park = None;
                    t.state = TaskState::Dropped;
                    t.ended_at = Some(Utc::now());
                }
            }
            // What the owner accepted in the project's folder is what the next task finds there.
            if let Some(base) = run.protect_base.as_mut().filter(|_| shared) {
                base.entries.extend(changed.0);
            }
            true
        })?;
        if !applied {
            return Err(EngineError::Conflict(format!("task {task} changed meanwhile: look at it again")));
        }
        cell.wake.notify_one();
        Ok(self.get(id).expect("the run exists"))
    }

    /// The owner reopens a declined finding (workflows.md section 27.6): open again; a task that needs the owner gets one more round.
    pub fn reopen_finding(&self, id: &str, task: &str, finding: &str) -> Result<Run, EngineError> {
        let cell = self.cell(id)?;
        super::flow::not_for_a_flow(&cell.run.lock().unwrap(), "its steps have no findings")?;
        {
            let run = cell.run.lock().unwrap();
            if !matches!(run.state, RunState::Working | RunState::Parked) {
                return Err(EngineError::Conflict(format!("the run is {}: continue it first", run.state.word())));
            }
            let t = run.task(task).ok_or_else(|| EngineError::NotFound(format!("no task '{task}' in this run")))?;
            if !t.rounds.iter().flat_map(|r| r.findings.iter()).any(|f| !f.id.is_empty() && f.id == finding) {
                return Err(EngineError::NotFound(format!("no finding '{finding}' in task {task}")));
            }
            if !matches!(t.state, TaskState::NeedsOwner | TaskState::Implementing | TaskState::InReview | TaskState::Changes) {
                return Err(EngineError::Conflict(format!("the task is {}: start a new run or Retry it", t.state.word())));
            }
        }
        let mut refused = None;
        self.modify(id, |run| {
            let t = run.task_mut(task).expect("checked");
            if let Err(why) = super::findings::reopen(t, finding, Utc::now()) {
                refused = Some(why);
                return;
            }
            if t.state == TaskState::NeedsOwner {
                t.extra_rounds += 1;
                t.round += 1;
                t.state = TaskState::Changes;
            }
        })?;
        if let Some(why) = refused {
            return Err(EngineError::Conflict(why));
        }
        cell.wake.notify_one();
        Ok(self.get(id).expect("the run exists"))
    }

    /// Record the keys of the tickets of a run (tickets.md section 9); `None` leaves a key as it is.
    pub fn set_tickets(&self, id: &str, run_key: Option<&str>, tasks: &HashMap<String, String>) -> Result<(), EngineError> {
        let changed = {
            let cell = self.cell(id)?;
            let run = cell.run.lock().unwrap();
            run_key.is_some_and(|k| run.ticket.as_deref() != Some(k)) || tasks.iter().any(|(t, k)| run.task(t).is_some_and(|t| t.ka_ticket.as_deref() != Some(k)))
        };
        if changed {
            self.modify(id, |run| {
                if let Some(k) = run_key {
                    run.ticket = Some(k.to_string());
                }
                for (t, k) in tasks {
                    if let Some(t) = run.task_mut(t) {
                        t.ka_ticket = Some(k.clone());
                    }
                }
            })?;
        }
        Ok(())
    }
}

/// The owner's assignees (workflows.md section 26.3): exactly a member's name, never guessed; a changed one is the owner's.
fn assign_edits(def: &super::definition::Definition, tasks: &mut [Task], edits: &[TaskEdit]) -> Result<(), EngineError> {
    for e in edits {
        let Some(name) = e.assignee.as_deref() else { continue };
        if !def.has_team() {
            return Err(EngineError::Invalid("tasks: this workflow has no team, so a task has no assignee".into()));
        }
        if def.member(name).is_none() {
            return Err(EngineError::Invalid(format!("tasks: the assignee of '{}' is a member of the team ({}), not '{}'", e.id, def.member_names().join(", "), super::attempts::clean(name).chars().take(40).collect::<String>())));
        }
        if let Some(t) = tasks.iter_mut().find(|t| t.id == e.id) {
            let team = t.team.get_or_insert_with(Default::default);
            if team.assignee != name {
                team.assignee = name.to_string();
                team.by = ClassBy::Owner;
            }
        }
    }
    Ok(())
}

/// The tasks after the owner's edits: order and titles, removed tasks gone; a task another one depends on cannot go.
fn apply_edits(tasks: &[Task], edits: &[TaskEdit]) -> Result<Vec<Task>, EngineError> {
    if edits.is_empty() {
        return Err(EngineError::Invalid("tasks: at least one task must stay".into()));
    }
    let mut out: Vec<Task> = Vec::new();
    for e in edits {
        let Some(t) = tasks.iter().find(|t| t.id == e.id) else { return Err(EngineError::Invalid(format!("tasks: no task '{}' in the plan", e.id))) };
        if out.iter().any(|o| o.id == e.id) {
            return Err(EngineError::Invalid(format!("tasks: '{}' is listed twice", e.id)));
        }
        let mut t = t.clone();
        if let Some(title) = e.title.as_deref().map(str::trim) {
            if title.is_empty() || title.chars().count() > 200 {
                return Err(EngineError::Invalid(format!("tasks: the title of '{}' is 1 to 200 characters", e.id)));
            }
            t.title = title.to_string();
        }
        if let Some(word) = e.class.as_deref() {
            // The owner's typing is never guessed: exactly one of the two words.
            let class = TaskClass::parse(word).ok_or_else(|| EngineError::Invalid(format!("tasks: the class of '{}' is routine or hard, not '{}'", e.id, super::attempts::clean(word).chars().take(40).collect::<String>())))?;
            if class != t.class {
                t.class = class;
                t.class_by = ClassBy::Owner;
            }
        }
        out.push(t);
    }
    for t in &out {
        if let Some(d) = t.depends_on.iter().find(|d| !out.iter().any(|o| &o.id == *d)) {
            return Err(EngineError::Invalid(format!("tasks: '{}' depends on '{d}', which was removed", t.id)));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, deps: &[&str]) -> Task {
        let mut t = Task::new(id, &format!("Title {id}"));
        t.depends_on = deps.iter().map(|d| d.to_string()).collect();
        t
    }

    #[test]
    fn edits_reorder_rename_and_remove() {
        let tasks = vec![t("a", &[]), t("b", &["a"]), t("c", &[])];
        let out = apply_edits(&tasks, &[TaskEdit { id: "c".into(), title: Some("First".into()), class: None, assignee: None }, TaskEdit { id: "a".into(), title: None, class: None, assignee: None }, TaskEdit { id: "b".into(), title: None, class: None, assignee: None }]).unwrap();
        assert_eq!(out.iter().map(|t| (t.id.as_str(), t.title.as_str())).collect::<Vec<_>>(), [("c", "First"), ("a", "Title a"), ("b", "Title b")]);
        assert!(apply_edits(&tasks, &[TaskEdit { id: "b".into(), title: None, class: None, assignee: None }]).unwrap_err().to_string().contains("depends on 'a', which was removed"));
        assert!(apply_edits(&tasks, &[TaskEdit { id: "zz".into(), title: None, class: None, assignee: None }]).is_err());
        assert!(apply_edits(&tasks, &[]).is_err());
        assert!(apply_edits(&tasks, &[TaskEdit { id: "a".into(), title: Some(" ".into()), class: None, assignee: None }]).is_err());
        assert!(apply_edits(&tasks, &[TaskEdit { id: "a".into(), title: None, class: None, assignee: None }, TaskEdit { id: "a".into(), title: None, class: None, assignee: None }]).is_err());
    }
}
