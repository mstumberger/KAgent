//! The guards of a workflow worker's session, as methods of `Agent`: the write-set of its task (workflows.md section 25.6) and its
//! sandbox box (section 29). Both are on the session's restriction and are read when a call runs.

use super::super::Agent;
use super::write_guard;

impl Agent {
    /// Limit the writes of a workflow worker: the protected paths of its run (workflows.md section 31), its task's write-set and actions
    /// (section 25.6). `None` lifts it (no caller of the engine does).
    pub fn set_write_guard(&self, session_id: &str, guard: Option<write_guard::WriteGuard>) {
        let mut restriction = self.restriction(session_id).unwrap_or_default();
        restriction.write_guard = guard;
        self.children.restrict(session_id, restriction);
    }

    /// The sandbox box of a workflow worker (workflows.md section 29); `None` lifts it. A coder's box goes into its job at launch.
    pub fn set_worker_box(&self, session_id: &str, wbox: Option<crate::sandbox::worker::WorkerBox>) {
        let mut restriction = self.restriction(session_id).unwrap_or_default();
        restriction.worker_box = wbox;
        self.children.restrict(session_id, restriction);
    }

    /// The box of `session_id`, when it is a workflow worker's.
    pub(crate) fn worker_box(&self, session_id: &str) -> Option<crate::sandbox::worker::WorkerBox> {
        self.restriction(session_id)?.worker_box
    }

    /// Why the box of a worker refuses this call before a card (root or the background in the sandbox, no sandbox on the machine).
    pub(crate) async fn box_refusal(&self, session_id: &str, tool: &str, input: &serde_json::Value) -> Option<String> {
        let wbox = self.worker_box(session_id)?;
        if let Some(why) = wbox.refusal(tool, input) {
            return Some(why);
        }
        if tool == "shell" {
            return wbox.missing_now().await.map(|why| crate::sandbox::worker::no_sandbox(&why));
        }
        None
    }

    /// Why a protected path or the write-set of `session_id` refuses this call (the engine is told), or `None`.
    pub(crate) fn write_refusal(&self, session_id: &str, tool: &str, input: &serde_json::Value, read_only: bool) -> Option<String> {
        let guard = self.restriction(session_id)?.write_guard?;
        let refused = guard.refusal(tool, input, read_only)?;
        if let Some(report) = &guard.report {
            report(&refused);
        }
        Some(refused.why)
    }
}
