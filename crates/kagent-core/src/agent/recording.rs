//! "Record for tests" in the loop (agent-loop.md G.2): while a conversation has it on, every turn, model request and tool result is
//! appended to its recording (`recording::Recorder`). Off: nothing is written and nothing is kept.

use std::sync::Arc;

use super::state::SessionState;
use super::Agent;
use crate::protocol::{Message, ToolCall};
use crate::recording::{status_of, RecResult, Recorder};

impl Agent {
    /// Where recordings are written. Unset: no conversation records, whatever its switch says.
    pub fn set_recorder(&self, recorder: Arc<Recorder>) {
        *self.recorder.lock().unwrap() = Some(recorder);
    }

    pub fn recorder(&self) -> Option<Arc<Recorder>> {
        self.recorder.lock().unwrap().clone()
    }

    /// The recorder, when this conversation switched recording on.
    pub(super) async fn recording_on(&self, state: &SessionState) -> Option<Arc<Recorder>> {
        let recorder = self.recorder()?;
        state.meta.lock().await.record_for_tests.then_some(recorder)
    }

    /// The results of one step, with what the replay needs to judge each tool.
    pub(super) fn record_results(&self, recorder: &Recorder, session_id: &str, calls: &[ToolCall], results: &[Message]) {
        for call in calls {
            if let Some(tool) = self.tools.get(&call.name) {
                let c = tool.contract();
                recorder.tool(session_id, &call.name, c.read_only, c.destructive);
            }
        }
        let rows = results.iter().map(|m| RecResult { id: m.tool_call_id.clone().unwrap_or_default(), name: m.tool_name.clone().unwrap_or_default(), status: status_of(m).into(), content: m.content.clone() }).collect();
        recorder.results(session_id, rows);
    }

    /// The recording of a session leaves with it.
    pub(super) fn recording_removed(&self, session_id: &str) {
        if let Some(recorder) = self.recorder() {
            recorder.remove(session_id);
        }
    }
}
