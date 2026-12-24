//! The queue of children waiting for a slot and the note of a call; moved from agent/children/registry.rs.

use super::*;

impl Children {
    /// The children still waiting for a slot, oldest first.
    pub(in crate::agent::children) fn queued(&self) -> Vec<String> {
        self.lock().queue.iter().cloned().collect()
    }

    /// The next child in turn, when a slot is free: it takes the slot.
    pub(in crate::agent::children) fn next_queued(&self) -> Option<String> {
        let mut inner = self.lock();
        if inner.running >= inner.max {
            return None;
        }
        loop {
            // An entry that is gone, or was cancelled while it waited, is skipped.
            let id = inner.queue.pop_front()?;
            let Some(child) = inner.children.get_mut(&id) else { continue };
            if child.view.status != ChildStatus::Queued {
                continue;
            }
            child.view.status = ChildStatus::Running;
            inner.running += 1;
            return Some(id);
        }
    }

    pub(in crate::agent::children) fn set_max(&self, max: usize) {
        self.lock().max = max;
    }

    /// A tool call of `session` started: when it is a running child, its last action and files are updated. The child to
    /// announce (`None` for a session that is no child, and while the last announcement is younger than 500 ms).
    pub(crate) fn note_call(&self, session: &str, name: &str, input: &serde_json::Value, summary: &str) -> Option<(String, ChildView)> {
        // The hash of the whole input is made before the lock: the lock only compares two integers.
        let hash = pulse::bounded_hash(name, &input.to_string());
        let mut inner = self.lock();
        let child = inner.children.get_mut(session)?;
        let summary = plain(&child.view.title, summary);
        child.view.last_action = Some(live::LastAction { tool: name.into(), summary, status: live::ActionStatus::Running, at: Utc::now() });
        child.watch = Watch { active_at: Some(Utc::now()), noted: false, ran_on: child.watch.ran_on.take() };
        child.rows.call(name, hash);
        if let Some((path, changed)) = live::touched(name, input) {
            live::add_touch(&mut child.view.files, path, changed);
        }
        if child.last_emit.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
            return None;
        }
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }
}
