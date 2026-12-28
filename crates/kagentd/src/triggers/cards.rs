//! The approval cards of the runs that triggers started (triggers.md section 2, rule 7): with `onApproval: deny` a card is answered with no at
//! once. Decided from the runs' records and the trigger as it is now, so it holds after a restart, for a run that outlived its trigger and for
//! everything below a worker.

use std::sync::Arc;

use kagent_core::permission::ApprovalRequest;
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::Engine;
use tokio::sync::broadcast::error::RecvError;

use super::fire::Triggers;
use crate::sections::TaskApproval;
use crate::tasks::runner::{above, TaskRunner};

pub(super) const DENIED: &str = "a trigger started this run and nobody is asked (Needs approval: skip it): this needs approval on the desktop";

impl Triggers {
    /// Deny `card` when it comes from a run of a trigger that says so. A trigger that is gone, or whose file is not the owner's, says so too.
    pub(super) async fn card(&self, runner: &dyn TaskRunner, engine: &Engine, card: &ApprovalRequest) {
        let Some(trigger) = above(runner, &card.session_id, |session| engine.trigger_of(session)).await else { return };
        let waits = self.store.get(&trigger).is_ok_and(|t| t.problem.is_none() && t.on_approval == TaskApproval::Wait);
        if !waits && runner.deny(&card.request_id, DENIED).await {
            tracing::info!(trigger, "denied in a run of the trigger: {}", card.tool);
        }
    }

    pub fn follow_cards(self: &Arc<Self>, runner: Arc<dyn TaskRunner>, engine: Arc<Engine>) {
        let (me, mut events) = (self.clone(), runner.events());
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(AgentEvent::ApprovalRequested(card)) => me.card(runner.as_ref(), &engine, &card).await,
                    Ok(_) => {}
                    // Events were missed: every card that waits now is looked at.
                    Err(RecvError::Lagged(_)) => {
                        for card in runner.waiting_cards() {
                            me.card(runner.as_ref(), &engine, &card).await;
                        }
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
    }
}
