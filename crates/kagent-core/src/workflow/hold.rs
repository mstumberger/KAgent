//! A task that waits for the owner (workflows.md section 17.5): at a budget or stalled. It is `parked` with a hold, no wake time and no
//! timer, and it does not count toward the parks of a usage limit (13.2).

use tokio_util::sync::CancellationToken;

use super::budget::Hold;
use super::engine::Engine;
use super::model::{Park, TaskState};
use crate::protocol::AgentEvent;

impl Engine {
    /// A worker of `task_id` was refused or stopped at `hold`: the task is parked for the owner. `false` when the run was stopped meanwhile or
    /// the task is not working any more.
    pub(super) fn park_hold(&self, run_id: &str, task_id: &str, cancel: &CancellationToken, hold: &Hold) -> bool {
        let now = self.now();
        let out = self.modify_if(run_id, Some(cancel), |run| {
            let t = run.task_mut(task_id)?;
            if !t.state.is_working() {
                return None;
            }
            // `parks` stays as it is: a hold is the owner's decision every time, so the cap of 13.2 has nothing to protect him from.
            let count = t.parked.entry(super::choose::stage_role(t.state).word().to_string()).or_default();
            match hold.kind {
                super::budget::HoldKind::Budget => count.budget += 1,
                super::budget::HoldKind::Stall => count.stall += 1,
            }
            t.park = Some(Park { reason: hold.reason(), until: None, since: now, stage: t.state, auto: false, hold: Some(hold.clone()) });
            t.state = TaskState::Parked;
            Some(t.title.clone())
        });
        let Ok(Some(Some(title))) = out else { return false };
        self.hold_notice(run_id, task_id, &title, hold);
        true
    }

    /// One notice and one line to the conversation that started the run, for each park: an unattended run (a schedule, Telegram, a task) is told
    /// the same way and then waits.
    fn hold_notice(&self, run_id: &str, task_id: &str, title: &str, hold: &Hold) {
        let Some(run) = self.get(run_id) else { return };
        let what = match hold.kind {
            super::budget::HoldKind::Budget => format!("task {task_id} \"{title}\" stopped at its budget: {}, used {} of {}. Raise it, pick another model, or stop.", hold.unit, hold.used, hold.limit),
            super::budget::HoldKind::Stall => format!("task {task_id} \"{title}\" {}. Continue it, pick another model, or stop.", hold.reason()),
        };
        let text = format!("Run \"{}\": {what}", run.title);
        self.agent.emit(AgentEvent::keyed_notice("warn", text.clone(), format!("run:{run_id}:budget:{task_id}")));
        self.tell_origin(&run, &format!("[Run {run_id} \"{}\" waits for the owner] {}", run.title, crate::agent::children::cut(&text, 500)));
    }

    /// The text of what a task is waiting for, when it waits for the owner at a hold.
    pub fn hold_of(task: &super::model::Task) -> Option<&Hold> {
        task.park.as_ref().filter(|_| task.state == TaskState::Parked).and_then(|p| p.hold.as_ref())
    }

    /// A task that is dropped or stopped while it waits at a hold says so in its error line (the report prints it).
    pub(super) fn stopped_note(task: &mut super::model::Task) {
        if let Some(h) = task.park.as_ref().and_then(|p| p.hold.as_ref()) {
            task.error = h.stopped_line();
        }
    }
}
