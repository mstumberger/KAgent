//! The cards of a goal turn (session-goal.md section 6.3): nobody is there to answer, so the driver denies them at once.

use kagent_core::protocol::{AgentEvent, TurnStatus};
use tokio::sync::broadcast;

use super::*;

impl Goals {
    /// Until the goal turn ends: every card of the goal turn, or of a conversation it started, is denied at once.
    pub(super) async fn watch(&self, session: &str, handle: kagent_core::agent::TurnHandle, mut cards: broadcast::Receiver<AgentEvent>) -> TurnStatus {
        let mut end = Box::pin(handle.wait());
        loop {
            tokio::select! {
                result = &mut end => {
                    self.deny_waiting(session);
                    return result.status;
                }
                event = cards.recv() => match event {
                    Ok(AgentEvent::ApprovalRequested(card)) => self.deny(session, &card),
                    Err(RecvError::Lagged(_)) => self.deny_waiting(session),
                    Ok(_) => {}
                    Err(RecvError::Closed) => return end.await.status,
                },
            }
        }
    }

    pub(super) fn deny_waiting(&self, session: &str) {
        for card in self.agent.broker().pending() {
            self.deny(session, &card);
        }
    }

    /// Only a card of work nobody attends: the goal turn's own, or one of a conversation that such a turn started. A card of a child
    /// the owner's own turn started waits for him, also while a goal turn runs.
    fn deny(&self, session: &str, card: &ApprovalRequest) {
        if !self.agent.permissions().is_unattended(&card.session_id) {
            return;
        }
        let mut at = card.session_id.clone();
        for _ in 0..MAX_DEPTH {
            if at == session {
                self.agent.broker().resolve(&card.request_id, ApprovalDecision::Deny { reason: Some(NEEDS_OWNER.to_string()) }, ApprovalVia::Rule);
                return;
            }
            match self.agent.parent_of(&at) {
                Some(parent) => at = parent,
                None => return,
            }
        }
    }
}
