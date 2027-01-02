//! A text that is left in a conversation and starts no turn (flows.md section 3.8, security work).

use std::sync::Arc;

use super::state::SessionState;
use super::Agent;
use crate::protocol::{Message, Via};

/// Holds the turns of a session off while a text is written into it; then what was sent meanwhile starts its turn.
struct Claim {
    agent: Arc<Agent>,
    session: String,
    state: Arc<SessionState>,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some((input, cancel)) = self.state.release() {
            self.agent.spawn_turn(&self.session, uuid::Uuid::new_v4().to_string(), input, self.state.clone(), cancel);
        }
    }
}

impl Agent {
    /// Keep `text` in `session_id` as a message that is not the owner's (`Via::Agent`) and start no turn with it, now or later: while a turn
    /// runs there it waits for the end of that, as what is queued behind a turn can start the next one, and no turn starts while it is written.
    pub async fn leave(self: &Arc<Self>, session_id: &str, text: &str) -> anyhow::Result<()> {
        let state = self.state(session_id).await?;
        while !state.claim() {
            self.wait_idle(session_id).await;
        }
        let claim = Claim { agent: self.clone(), session: session_id.to_string(), state };
        self.wrote_into(session_id, crate::audit::remote::words());
        let message = Message::user(text).with_via(Via::Agent);
        // In a task of its own: a caller that is stopped here leaves no half of it, and no session that stays claimed.
        tokio::spawn(async move { claim.agent.push_messages(&claim.session, &claim.state, vec![message]).await }).await?
    }
}
