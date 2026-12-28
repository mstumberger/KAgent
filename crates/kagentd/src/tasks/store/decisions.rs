//! The decision log of a task (automations.md section 10, rule 6): kept on the task record, the last 100.

use chrono::{DateTime, Local};

use super::policy::{Decision, Word};
use super::{chars, Task, TaskError, TaskStore};

const MAX_DECISIONS: usize = 100;
const REASON_CHARS: usize = 200;

pub(crate) fn record(at: DateTime<Local>, slot: DateTime<Local>, decision: Word, reason: String, run: Option<String>) -> Decision {
    Decision { at, slot, decision, reason: chars(&reason, REASON_CHARS).to_string(), count: None, run, key: None }
}

pub(super) fn note(task: &mut Task, decision: Decision) {
    tracing::info!(task = %task.id, decision = %decision.decision, "the time {}: {}", decision.slot.format("%a %d %b %H:%M"), decision.reason);
    task.decisions.push(decision);
    let over = task.decisions.len().saturating_sub(MAX_DECISIONS);
    task.decisions.drain(..over);
}

impl TaskStore {
    /// The decisions of a task, oldest first.
    pub fn decisions(&self, id: &str) -> Result<Vec<Decision>, TaskError> {
        self.index_of(id).map(|i| self.inner.lock().unwrap().tasks[i].decisions.clone())
    }

    /// A decision about the run that is claimed now (its start found a reason not to). "Run now" records nothing. Saved by `finish`.
    pub fn note_running(&self, id: &str, word: Word, reason: &str, run: Option<String>, now: DateTime<Local>) {
        let mut inner = self.inner.lock().unwrap();
        let Some(slot) = inner.running.get(id).and_then(|r| r.slot) else { return };
        if let Ok(i) = Self::find(&inner.tasks, id) {
            note(&mut inner.tasks[i], record(now, slot, word, reason.to_string(), run));
        }
    }

    /// The tasks of kind `workflow`, whose runs the engine knows.
    pub fn workflow_tasks(&self) -> Vec<Task> {
        self.inner.lock().unwrap().tasks.iter().filter(|t| t.kind == super::KIND_WORKFLOW).cloned().collect()
    }
}
