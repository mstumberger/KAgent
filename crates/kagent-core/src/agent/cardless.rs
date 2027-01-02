//! A call that may raise no card (flows.md section 3.5, security work): a tool node of a flow with nobody there. What the permission engine
//! allows runs; where a card would go up the call ends instead, and the caller is told, so it can hold its step for the owner.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::Agent;
use crate::model::{CallSource, CALL_SOURCE};
use crate::protocol::{Message, ToolCall, ToolCallStatus};
use crate::tool::PrivilegeMethod;

/// What the call is refused with where its card would be.
pub(super) const NOBODY: &str = "nobody is there to be asked";

tokio::task_local! {
    /// Set around a call that may raise no card; true once one would have gone up.
    static WOULD_ASK: Arc<AtomicBool>;
}

/// Asked where a card is about to go up: may it not?
pub(super) fn stops_here() -> bool {
    WOULD_ASK.try_with(|asked| asked.store(true, Ordering::SeqCst)).is_ok()
}

/// Is a call made with nobody there? Unlike `stops_here` it says nothing to the caller.
pub(super) fn nobody_there() -> bool {
    WOULD_ASK.try_with(|_| ()).is_ok()
}

impl Agent {
    /// `execute_call` in `session_id` with nobody there: the same checks in the same order, as a call of a task. The last value: it did not
    /// run because it would have asked.
    pub(crate) async fn execute_unasked(&self, session_id: &str, turn_id: &str, call: &ToolCall, cancel: &CancellationToken) -> (Message, ToolCallStatus, bool) {
        let asked = Arc::new(AtomicBool::new(false));
        let run = self.execute_call(session_id, turn_id, call, cancel, PrivilegeMethod::None);
        let (message, status) = WOULD_ASK.scope(asked.clone(), CALL_SOURCE.scope(CallSource::Task, run)).await;
        (message, status, asked.load(Ordering::SeqCst))
    }
}
