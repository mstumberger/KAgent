//! The policy `deny` of an unattended task covers what it started (agents.md section 2c, automations.md section 3): a card of the
//! task's session, of a subagent of it, of a worker of a workflow run it started or of anything below is answered as denied. What
//! still runs when the task's turn has ended stays under the policy until it ends.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::permission::ApprovalRequest;
use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast::{self, error::{RecvError, TryRecvError}};

use super::{TaskRunner, NEEDS_APPROVAL};

/// Delegation is one level deep today; the walk up is bounded, so a wrong record can never make it endless.
const MAX_DEPTH: usize = 8;

/// The guard of the children left behind looks again this often, also when it hears nothing.
const LOOK: Duration = Duration::from_secs(5);

/// From session `asking` up through what started it: what `find` says of the first session it knows.
pub(crate) async fn above<T>(runner: &dyn TaskRunner, asking: &str, find: impl Fn(&str) -> Option<T> + Send + Sync) -> Option<T> {
    let mut at = asking.to_string();
    for _ in 0..MAX_DEPTH {
        if let Some(found) = find(&at) {
            return Some(found);
        }
        at = runner.parent_of(&at).await?;
    }
    None
}

/// Whether `asking` is `session` or was started below it.
async fn below(runner: &dyn TaskRunner, session: &str, asking: &str) -> bool {
    above(runner, asking, |at| (at == session).then_some(())).await.is_some()
}

/// Deny `card` when it comes from `session` or from below it: the line of the run's result, when it was denied here.
pub(super) async fn deny(runner: &dyn TaskRunner, session: &str, card: &ApprovalRequest) -> Option<String> {
    let denied = below(runner, session, &card.session_id).await && runner.deny(&card.request_id, NEEDS_APPROVAL).await;
    denied.then(|| format!("{}: {}", card.tool, card.summary))
}

/// Events were missed: deny the cards of `session` and from below it that wait now, their lines.
pub(super) async fn catch_up(runner: &dyn TaskRunner, session: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for card in runner.waiting_cards() {
        lines.extend(deny(runner, session, &card).await);
    }
    lines
}

/// The turn has ended: deny the cards that were raised before that and not read yet (their lines are returned), and keep the
/// policy over the children that still run, in a task of its own.
pub(super) async fn settle(runner: &Arc<dyn TaskRunner>, session: &str, mut cards: broadcast::Receiver<AgentEvent>) -> Vec<String> {
    let mut lines = Vec::new();
    loop {
        match cards.try_recv() {
            Ok(AgentEvent::ApprovalRequested(card)) => lines.extend(deny(runner.as_ref(), session, &card).await),
            Err(TryRecvError::Lagged(_)) => lines.extend(catch_up(runner.as_ref(), session).await),
            Ok(_) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
        }
    }
    let left: HashSet<String> = runner.open_children(session).await.into_iter().collect();
    if !left.is_empty() {
        tracing::info!(session, children = left.len(), "subagents or workflow runs of an unattended task still run: their approval cards stay denied");
        tokio::spawn(guard(runner.clone(), session.to_string(), left, cards));
    }
    lines
}

/// Deny the cards of the children `left` of a run that is over, until the last of them has ended. Only those: a session with the
/// policy `reuse` may have a new run by then, whose own loop answers (and lists) the cards of the children it starts.
async fn guard(runner: Arc<dyn TaskRunner>, session: String, left: HashSet<String>, mut cards: broadcast::Receiver<AgentEvent>) {
    let mut look = tokio::time::interval(LOOK);
    loop {
        tokio::select! {
            _ = look.tick() => {
                if !runner.open_children(&session).await.iter().any(|id| left.contains(id)) {
                    return;
                }
            }
            event = cards.recv() => match event {
                Ok(AgentEvent::ApprovalRequested(card)) => {
                    for child in &left {
                        if let Some(line) = deny(runner.as_ref(), child, &card).await {
                            tracing::info!(session, child, "denied after the task's turn ended: {line}");
                            break;
                        }
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    for child in &left {
                        for line in catch_up(runner.as_ref(), child).await {
                            tracing::info!(session, child, "denied after the task's turn ended: {line}");
                        }
                    }
                }
                Ok(_) => {}
                Err(RecvError::Closed) => return,
            }
        }
    }
}
