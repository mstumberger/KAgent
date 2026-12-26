//! The owner's messages to a child, interrupts and the result of a call; moved from agent/children/registry.rs.

use super::*;

impl Children {
    /// The owner's message to child `id`: a receipt `queued` on its view. Its id, the parent and the view to announce.
    pub(crate) fn steer_add(&self, id: &str, text: &str, interrupt: bool) -> Option<(String, String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        let steer_id = format!("st_{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
        child.view.steering.push(live::Steering { id: steer_id.clone(), text: text.into(), interrupt, state: live::SteerState::Queued, at: Utc::now(), delivered_at: None });
        if child.view.steering.len() > live::MAX_STEERING {
            // The oldest that was read goes first.
            let at = child.view.steering.iter().position(|s| s.state == live::SteerState::Delivered).unwrap_or(0);
            child.view.steering.remove(at);
        }
        Some((steer_id, child.parent.clone(), child.view.clone()))
    }

    /// The worker read these messages: the receipts become `delivered`. The view to announce, when any changed.
    pub(crate) fn steer_delivered(&self, id: &str, steer_ids: &[String]) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        let mut changed = false;
        for s in child.view.steering.iter_mut().filter(|s| s.state == live::SteerState::Queued && steer_ids.contains(&s.id)) {
            s.state = live::SteerState::Delivered;
            s.delivered_at = Some(Utc::now());
            changed = true;
        }
        changed.then(|| (child.parent.clone(), child.view.clone()))
    }

    /// The ids of the receipts of an interrupt that wait to be read.
    pub(crate) fn queued_interrupts(&self, id: &str) -> Vec<String> {
        let inner = self.lock();
        inner.children.get(id).map(|c| c.view.steering.iter().filter(|s| s.interrupt && s.state == live::SteerState::Queued).map(|s| s.id.clone()).collect()).unwrap_or_default()
    }

    /// Mark (or unmark) child `id` as interrupted.
    pub(crate) fn mark_interrupt(&self, id: &str, yes: bool) {
        if let Some(child) = self.lock().children.get_mut(id) {
            child.interrupted = yes;
        }
    }

    /// Was `id` interrupted? Reading it clears it.
    pub(crate) fn take_interrupt(&self, id: &str) -> bool {
        self.lock().children.get_mut(id).is_some_and(|c| std::mem::take(&mut c.interrupted))
    }

    /// The call of `session` ended with `status` (also a call refused before it ran): always announced.
    pub(crate) fn note_result(&self, session: &str, name: &str, summary: &str, status: crate::protocol::ToolCallStatus, output: &str) -> Option<(String, ChildView)> {
        let now = live::ActionStatus::of(status);
        // Only an error or a refusal is hashed (never under the lock).
        let hash = if matches!(now, live::ActionStatus::Error | live::ActionStatus::Refused) { pulse::bounded_hash(name, output) } else { 0 };
        let mut inner = self.lock();
        let child = inner.children.get_mut(session)?;
        let summary = plain(&child.view.title, summary);
        child.rows.result(name, now, hash);
        child.watch = Watch { active_at: Some(Utc::now()), noted: false, ran_on: child.watch.ran_on.take() };
        match child.view.last_action.as_mut() {
            Some(a) if a.tool == name && a.status == live::ActionStatus::Running => a.status = now,
            _ => child.view.last_action = Some(live::LastAction { tool: name.into(), summary, status: now, at: Utc::now() }),
        }
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }
}
