//! An approval card while there is no window (footprint.md section 8.6). The card is the daemon's: the broker keeps it and
//! its turn waits for the owner whether or not a window exists, so closing the window answers nothing. The window used to
//! be a minimized browser that nobody saw either; now the owner is also told on the desktop that something waits, and the
//! card is in the page as soon as the window is opened again (`GET /api/state` `pendingApprovals`). The notice names
//! no command and no path: a notification can be read on a locked screen. The window is not opened by itself. Where the
//! notification server shows buttons, the notice has "Open" and "Deny" and never "Allow" (notices.md section 7, `buttons.rs`).

mod buttons;
mod dbus;

use std::sync::Arc;

use futures::StreamExt;

use kagent_core::permission::{ApprovalKind, ApprovalRequest};
use kagent_core::protocol::AgentEvent;

use self::buttons::{Buttons, Press, Shown};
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

/// Notify for every card that is raised while the window is hidden or closed: with the buttons where the server has them, else the
/// plain notice. A test daemon (`KAGENT_NO_NOTIFY`) connects to no bus and sends nothing, as before.
pub fn start(st: Arc<crate::AppState>) {
    let mut rx = st.events.subscribe();
    tokio::spawn(async move {
        let bus = if st.notifier.desktop_on() { dbus::Dbus::connect().await.map(Arc::new) } else { None };
        let buttons = Arc::new(Buttons::default());
        if let Some(bus) = &bus {
            presses(st.clone(), bus.clone(), buttons.clone());
        }
        loop {
            match rx.recv().await {
                Ok(AgentEvent::ApprovalRequested(card)) if unseen(st.windows.current_mode()) => {
                    let n = notification(&card);
                    let shown = match &bus {
                        Some(bus) => buttons.show(bus.as_ref(), &n, &card.request_id).await,
                        None => Shown::Plain,
                    };
                    if shown == Shown::Plain {
                        let _ = st.notifier.send(n).await;
                    }
                }
                // Answered anywhere: its notice goes, and a press on it does nothing.
                Ok(AgentEvent::ApprovalResolved { request_id, .. }) => {
                    if let (Some(bus), Some(id)) = (&bus, buttons.answered(&request_id)) {
                        buttons.close(bus.as_ref(), id).await;
                    }
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
}

/// The presses of the notices' buttons: Open opens the window, Deny denies the card that notice was made for, once. Only signals of the
/// unique name that owns the notification server count; when the owner changes, the ids of the old one are forgotten.
fn presses(st: Arc<crate::AppState>, bus: Arc<dbus::Dbus>, buttons: Arc<Buttons>) {
    tokio::spawn(async move {
        let (Some(mut messages), Some(mut owners)) = (bus.messages().await, bus.owner_changes().await) else { return };
        buttons.owner_is(bus.owner().await);
        loop {
            let m = tokio::select! {
                m = messages.next() => m,
                o = owners.next() => {
                    match o {
                        Some(o) => {
                            if let Some(owner) = o.ok().as_ref().and_then(dbus::owner_change) {
                                buttons.owner_is(owner);
                            }
                            continue;
                        }
                        None => return,
                    }
                }
            };
            let Some(m) = m else { return };
            let Some((sender, signal)) = m.ok().as_ref().and_then(dbus::signal) else { continue };
            match buttons.signal_from(&sender, signal) {
                Some(Press::Open) => {
                    if let Err(e) = st.windows.show().await {
                        tracing::warn!("the window did not open from the card's notice: {e}");
                    }
                }
                Some(Press::Deny(card)) if buttons::deny(st.agent.broker(), &card) => {
                    tracing::info!(card, "a card was denied from its desktop notice");
                }
                // Answered already (the card route refused): nothing to do.
                Some(Press::Deny(_)) => {}
                None => {}
            }
        }
    });
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_buttons;
