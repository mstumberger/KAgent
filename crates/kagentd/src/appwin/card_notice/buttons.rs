//! The buttons of a card's desktop notice (notices.md section 7): "Open" and "Deny", never "Allow". Any program of the owner's session can
//! call the notification server or send its signals, so a press cannot be told from an imitated one: a faked Deny only refuses a card, a
//! faked Allow would run what nobody approved. `Buttons` is the logic with no bus in it (tested below): which card a notice was made for,
//! a Deny used once and only for that card. `NoticeBus` is the notification server (`dbus.rs`, or a fake in the tests).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker};

use crate::notify::Notification;

pub const OPEN: &str = "open";
pub const DENY: &str = "deny";
/// The buttons, key and label: there is no third.
pub const ACTIONS: [(&str, &str); 2] = [(OPEN, "Open"), (DENY, "Deny")];
/// The reason a Deny of the notice gives the card.
pub const DENIED: &str = "denied from the desktop notice";

/// The desktop's notification server.
#[async_trait]
pub trait NoticeBus: Send + Sync {
    /// It shows buttons (`GetCapabilities` lists `actions`). False when there is no bus or no server either.
    async fn has_actions(&self) -> bool;
    /// Show the notice with these buttons; its id, `None` when the server refused it.
    async fn show(&self, n: &Notification, actions: &[(&str, &str)]) -> Option<u32>;
    /// Take the notice away.
    async fn close(&self, id: u32);
}

/// What the server tells of a notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// `ActionInvoked(id, key)`.
    Action { id: u32, key: String },
    /// `NotificationClosed(id, reason)`.
    Closed { id: u32 },
}

/// What a press does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    /// Open the window: nothing is answered.
    Open,
    /// Deny this card, by the card route.
    Deny(String),
}

/// How a card's notice went out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// With the buttons, as notice `id`.
    Buttons(u32),
    /// The server has no buttons (or no bus): the plain notice of before is to be sent.
    Plain,
}

/// The notices with buttons that are up, by notice id, with the id of the card each was made for.
#[derive(Default)]
pub struct Buttons {
    cards: Mutex<HashMap<u32, String>>,
}

impl Buttons {
    /// Show the notice of `card` with its buttons when the server has them.
    pub async fn show(&self, bus: &dyn NoticeBus, n: &Notification, card: &str) -> Shown {
        if !bus.has_actions().await {
            return Shown::Plain;
        }
        match bus.show(n, &ACTIONS).await {
            Some(id) => {
                self.cards.lock().unwrap().insert(id, card.to_string());
                Shown::Buttons(id)
            }
            None => Shown::Plain,
        }
    }

    /// A signal of the server: the press it means, if any. A Deny is used once, only for a notice of ours, and only for its own card.
    pub fn signal(&self, s: Signal) -> Option<Press> {
        let mut cards = self.cards.lock().unwrap();
        match s {
            Signal::Closed { id } => {
                cards.remove(&id);
                None
            }
            Signal::Action { id, key } if key == OPEN => cards.contains_key(&id).then_some(Press::Open),
            Signal::Action { id, key } if key == DENY => cards.remove(&id).map(Press::Deny),
            Signal::Action { .. } => None,
        }
    }

    /// The card was answered (anywhere): the notice made for it, to take away; a press on it does nothing from now on.
    pub fn answered(&self, card: &str) -> Option<u32> {
        let mut cards = self.cards.lock().unwrap();
        let id = cards.iter().find(|(_, c)| c.as_str() == card).map(|(id, _)| *id)?;
        cards.remove(&id);
        Some(id)
    }
}

/// Deny `card` as a click on Deny in the window does (`POST /api/approvals/:id`). False: it was answered already.
pub fn deny(broker: &PermissionBroker, card: &str) -> bool {
    broker.resolve(card, ApprovalDecision::Deny { reason: Some(DENIED.into()) }, ApprovalVia::Click)
}
