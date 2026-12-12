//! The folder of each loaded session, readable without waiting (mcp-client.md section 10.6): the tools of a source that are offered
//! per project (the code graph) are filtered at every request and again when a call runs, and both paths are synchronous. The value is
//! the meta's `project`, written when a session is loaded and after every change of its meta.

use std::collections::HashMap;
use std::sync::Mutex;

use super::Agent;

#[derive(Default)]
pub(crate) struct Folders(Mutex<HashMap<String, Option<String>>>);

impl Folders {
    pub(crate) fn set(&self, session_id: &str, project: Option<String>) {
        self.0.lock().unwrap().insert(session_id.to_string(), project.filter(|p| !p.trim().is_empty()));
    }

    pub(crate) fn get(&self, session_id: &str) -> Option<String> {
        self.0.lock().unwrap().get(session_id).cloned().flatten()
    }

    pub(crate) fn forget(&self, session_id: &str) {
        self.0.lock().unwrap().remove(session_id);
    }
}

impl Agent {
    /// The folder of `session_id` as last loaded or changed; `None` for a session not loaded yet or without one.
    pub fn folder_now(&self, session_id: &str) -> Option<String> {
        self.folders.get(session_id)
    }

    /// The turn that runs now is unattended work: a task, a workflow worker or a subagent (routes.md uses the same sources).
    pub fn unattended_now(&self, session_id: &str) -> bool {
        matches!(crate::model::current_source(), crate::model::CallSource::Task | crate::model::CallSource::Subagent) || self.is_child(session_id)
    }

    /// Whether a tool of the registry's source is offered to `session_id` (its folder, attended or not). Built-in tools always are.
    pub(crate) fn offered_here(&self, session_id: &str, name: &str) -> bool {
        if !crate::tools::is_mcp(name) {
            return true;
        }
        let Some(source) = self.tools.source() else { return true };
        source.offered_in(name, self.folder_now(session_id).as_deref(), self.unattended_now(session_id))
    }
}
