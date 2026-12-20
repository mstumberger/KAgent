//! The loop's two rules about what the owner did not ask (`crate::unasked`, agent-loop.md section H): the calls of a
//! turn that only follows a bare acknowledgement, or a vague question right after a failure, are answered "not executed".

use tokio_util::sync::CancellationToken;

use super::state::SessionState;
use super::Agent;
use crate::permission::Origin;
use crate::protocol::{Message, ToolCall, ToolCallStatus};
use crate::tool::PrivilegeMethod;
use crate::unasked::{judge, Unasked};

impl Agent {
    /// What the owner's latest words are, judged against what came before them. `None` when nothing is enforced.
    async fn unasked_of_turn(&self, state: &SessionState) -> Option<Unasked> {
        // Small talk after the owner stopped the work (agent-loop.md H.2a): no call runs.
        if state.pause.lock().unwrap().words_only() {
            return Some(Unasked::Stopped);
        }
        let messages = state.messages.lock().await;
        let at = messages.iter().rposition(|m| m.is_user_turn())?;
        judge(&messages[at].content, &messages[..at])
    }

    /// The live voice bridge: the call of a turn whose owner's words are `heard` (not stored yet), refused or not.
    pub async fn unasked_refusal(&self, session_id: &str, heard: &str, call: &ToolCall) -> Option<String> {
        let state = self.state(session_id).await.ok()?;
        let before = state.messages.lock().await.clone();
        judge(heard, &before)?.refuses(&call.name, &call.input)
    }

    /// `execute_calls_from` for the calls of the loop: a call the rules refuse gets its refusal as its result, in order.
    pub(super) async fn execute_asked_calls(&self, session_id: &str, turn_id: &str, state: &SessionState, calls: &[ToolCall], cancel: &CancellationToken, privilege: PrivilegeMethod, origin: Origin) -> Vec<(Message, ToolCallStatus)> {
        let Some(unasked) = self.unasked_of_turn(state).await else {
            return self.execute_calls_with_status(session_id, turn_id, calls, cancel, privilege, origin).await;
        };
        let mut results: Vec<Option<(Message, ToolCallStatus)>> = vec![None; calls.len()];
        let mut run = Vec::new();
        for (i, c) in calls.iter().enumerate() {
            match unasked.refuses(&c.name, &c.input) {
                Some(why) => results[i] = Some(self.finish(session_id, turn_id, c, ToolCallStatus::NotDone, why, std::time::Instant::now(), format!("{} (not asked)", c.name), origin)),
                None => run.push(i),
            }
        }
        let allowed: Vec<ToolCall> = run.iter().map(|&i| calls[i].clone()).collect();
        if !allowed.is_empty() {
            for (i, m) in run.into_iter().zip(self.execute_calls_with_status(session_id, turn_id, &allowed, cancel, privilege, origin).await) {
                results[i] = Some(m);
            }
        }
        results.into_iter().map(|m| m.expect("every call has a result")).collect()
    }
}
