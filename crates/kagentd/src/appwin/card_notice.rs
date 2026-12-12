//! An approval card while there is no window (footprint.md section 8.6). The card is the daemon's: the broker keeps it and
//! its turn waits for the owner whether or not a window exists, so closing the window answers nothing. The window used to
//! be a minimized browser that nobody saw either; now the owner is also told on the desktop that something waits, and the
//! card is in the page as soon as the window is opened again (`GET /api/state` `pendingApprovals`). The notice names
//! no command and no path: a notification can be read on a locked screen. The window is not opened by itself.

use std::sync::Arc;

use kagent_core::permission::{ApprovalKind, ApprovalRequest};
use kagent_core::protocol::AgentEvent;

use super::Mode;
use crate::notify::{Channel, Notification, Urgency};

/// Whether the owner has no way to see the card on the screen (pure, tested).
pub fn unseen(mode: Mode) -> bool {
    mode == Mode::Hidden
}

/// The desktop notification for a card (pure, tested): the tool's name and what it is, never the command.
pub fn notification(card: &ApprovalRequest) -> Notification {
    let what = match card.kind {
        ApprovalKind::Plan => "a plan to approve".to_string(),
        ApprovalKind::Question => "a question to answer".to_string(),
        ApprovalKind::Spend => "an expensive model request to send, summarize first or cancel".to_string(),
        _ => format!("a request to run {}", card.tool),
    };
    Notification {
        title: "KAgent is waiting for you".into(),
        body: format!("There is {what}. Open KAgent from the tray to answer it; nothing happens until you do."),
        urgency: Urgency::Critical,
        channels: vec![Channel::Desktop],
    }
}

/// Notify for every card that is raised while the window is hidden or closed.
pub fn start(st: Arc<crate::AppState>) {
    let mut rx = st.events.subscribe();
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(AgentEvent::ApprovalRequested(card)) if unseen(st.windows.current_mode()) => {
                    let _ = st.notifier.send(notification(&card)).await;
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
}

#[cfg(test)]
mod tests;
