//! Counting what the workers of a run used (workflows.md section 14): which run and task a session counts toward, and the sums.

use super::budget;
use super::definition::Role;
use super::engine::Engine;
use super::usage::Reported;

impl Engine {
    /// The run, task and worker session a session counts toward: a worker, or a subagent a worker started (14.1).
    pub(super) fn owner_of(&self, session: &str) -> Option<(String, String, String)> {
        let mut s = session.to_string();
        for _ in 0..4 {
            if let Some((run, task)) = self.workers.lock().unwrap().get(&s).cloned() {
                return Some((run, task, s));
            }
            s = self.agent.parent_of(&s)?;
        }
        None
    }

    /// Count what a session's answers (or a coder's report) said against its run, task, worker and attempt.
    pub(super) fn count(&self, session: &str, reported: Reported) {
        let Some((run_id, task, worker)) = self.owner_of(session) else { return };
        let role = self.gate.live.lock().unwrap().get(&worker).map_or(Role::Implementer, |l| l.role);
        // The report replaces what the stream counted: never both at once (budget_warn.rs).
        self.gate.streamed.lock().unwrap().remove(&worker);
        let _ = self.modify(&run_id, |run| {
            run.usage.add(&reported);
            if task.is_empty() {
                run.planner_usage.add(&reported);
            } else if let Some(t) = run.task_mut(&task) {
                t.usage.add(&reported);
                if let Some(w) = t.workers.iter_mut().find(|w| w.session == worker) {
                    w.usage.add(&reported);
                    w.model = reported.model.clone().or(w.model.take());
                }
                if let Some(a) = t.attempts.last_mut().filter(|a| a.ended_at.is_none()) {
                    a.usage.add(&reported);
                }
            }
            // An answer that passed a limit is recorded as such (workflows.md section 17.3).
            budget::note_over(run, &task, role);
        });
    }

    /// Add the wall time of a worker that ended.
    pub(super) fn count_seconds(&self, run_id: &str, task: &str, session: &str, seconds: u64) {
        let role = self.gate.live.lock().unwrap().get(session).map_or(Role::Implementer, |l| l.role);
        let _ = self.modify(run_id, |run| {
            run.usage.add_seconds(seconds);
            if task.is_empty() {
                run.planner_usage.add_seconds(seconds);
            } else if let Some(t) = run.task_mut(task) {
                t.usage.add_seconds(seconds);
                if let Some(w) = t.workers.iter_mut().find(|w| w.session == session) {
                    w.usage.add_seconds(seconds);
                }
                if let Some(a) = t.attempts.last_mut().filter(|a| a.ended_at.is_none()) {
                    a.usage.add_seconds(seconds);
                }
            }
            budget::note_over(run, task, role);
        });
    }
}
