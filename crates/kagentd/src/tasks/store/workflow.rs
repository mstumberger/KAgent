//! The schedule of a workflow (workflows.md section 12.4): one task of kind `workflow` per definition, made, changed and removed only
//! by the owner's workflow routes. The Tasks routes and the `tasks` tool change its switch and nothing else.

use super::policy::{Overlap, Policy};
use super::*;
use crate::tasks::schedule::Schedule;

/// The id of the task that schedules the workflow `name`.
pub fn workflow_task_id(name: &str) -> String {
    format!("task_wf_{name}")
}

impl TaskStore {
    /// The schedule of a workflow, if it has one.
    pub fn workflow_task(&self, name: &str) -> Option<Task> {
        self.get(&workflow_task_id(name)).filter(|t| t.workflow.as_ref().is_some_and(|w| w.name == name))
    }

    /// Make or change the schedule of `name`. `enabled` left out keeps the switch (a new one is on). True when it was made.
    pub fn set_workflow(&self, name: &str, goal: &str, project: &str, schedule: Schedule, enabled: Option<bool>, now: DateTime<Local>) -> (Task, bool) {
        let id = workflow_task_id(name);
        let mut inner = self.inner.lock().unwrap();
        let created = !inner.tasks.iter().any(|t| t.id == id);
        if created {
            let defaults = self.defaults();
            inner.tasks.push(Task {
                id: id.clone(),
                title: format!("Workflow: {name}"),
                what: goal.into(),
                kind: KIND_WORKFLOW.into(),
                schedule: Some(schedule.clone()),
                deliver: Vec::new(),
                on_approval: defaults.on_approval,
                session: SessionPolicy::New,
                timeout_min: 10,
                enabled: enabled.unwrap_or(true),
                created_at: crate::tasks::schedule::stamp(now),
                next_run: schedule.next_run(now),
                last_run: None,
                last_status: None,
                last_result: None,
                last_session: None,
                session_id: None,
                runs: Vec::new(),
                runs_before: 0,
                done: false,
                builtin: None,
                workflow: Some(WorkflowJob { name: name.into(), project: project.into() }),
                context_off: Default::default(),
                policy: Default::default(),
                decisions: Vec::new(),
                queued_slot: None,
            });
        } else {
            let task = inner.tasks.iter_mut().find(|t| t.id == id).expect("it was found above");
            let moved = task.schedule.as_ref() != Some(&schedule);
            let on = enabled.unwrap_or(task.enabled);
            let flipped = on && !task.enabled;
            task.what = goal.into();
            task.workflow = Some(WorkflowJob { name: name.into(), project: project.into() });
            task.kind = KIND_WORKFLOW.into();
            task.enabled = on;
            task.schedule = Some(schedule.clone());
            if moved || !on {
                task.queued_slot = None;
            }
            if moved || flipped || task.next_run.is_none() {
                task.next_run = schedule.next_run(now);
                task.done = false;
            }
        }
        let task = inner.tasks.iter().find(|t| t.id == id).cloned().expect("it was made above");
        self.save(&inner);
        (task, created)
    }

    /// The owner's policy of the schedule of `name` (automations.md section 10).
    pub fn set_workflow_policy(&self, name: &str, policy: Policy) {
        let id = workflow_task_id(name);
        let mut inner = self.inner.lock().unwrap();
        let Some(task) = inner.tasks.iter_mut().find(|t| t.id == id && t.workflow.is_some()) else { return };
        task.policy = policy;
        if policy.overlap != Overlap::QueueOne {
            task.queued_slot = None;
        }
        self.save(&inner);
    }

    /// Remove the schedule of `name`; true when there was one. A run that is going ends by itself.
    pub fn remove_workflow(&self, name: &str) -> bool {
        let id = workflow_task_id(name);
        let mut inner = self.inner.lock().unwrap();
        let Some(i) = inner.tasks.iter().position(|t| t.id == id && t.workflow.is_some()) else { return false };
        inner.tasks.remove(i);
        inner.requested.remove(&id);
        inner.running.remove(&id);
        self.save(&inner);
        true
    }
}
