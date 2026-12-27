//! The one extra request of a child whose answer did not follow its contract (agents.md section 12.4), and whether the owner
//! asked a running child to stop: a stop between its two turns finds no turn to cancel.

use super::*;

impl Children {
    /// Hold `id` to `schema` for the retry: its tools are refused while it is held. `None` frees it.
    pub(in super::super) fn hold_retry(&self, id: &str, schema: Option<serde_json::Value>) {
        let mut inner = self.lock();
        match &schema {
            Some(_) => inner.retrying.insert(id.to_string()),
            None => inner.retrying.remove(id),
        };
        if let Some(r) = inner.restrictions.get_mut(id) {
            r.answer_schema = schema;
        }
    }

    pub(in super::super) fn is_retrying(&self, id: &str) -> bool {
        self.lock().retrying.contains(id)
    }

    pub(in super::super) fn ask_stop(&self, id: &str) {
        self.lock().stopped.insert(id.to_string());
    }

    /// The kill switch: every child there is.
    pub(in super::super) fn ask_stop_all(&self) {
        let mut inner = self.lock();
        let all: Vec<String> = inner.children.keys().cloned().collect();
        inner.stopped.extend(all);
    }

    pub(in super::super) fn stop_asked(&self, id: &str) -> bool {
        self.lock().stopped.contains(id)
    }
}
