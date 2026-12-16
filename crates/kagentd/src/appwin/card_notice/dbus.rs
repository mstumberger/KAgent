//! The desktop's notification server on the session bus (the Desktop Notifications Specification, `org.freedesktop.Notifications`;
//! from documentation, not recorded): `GetCapabilities`, `Notify`, `CloseNotification`, and the signals `ActionInvoked` and
//! `NotificationClosed`. Never used by a test: the tests have a fake bus, and a test daemon (`KAGENT_NO_NOTIFY`) connects to no bus.

use std::collections::HashMap;

use async_trait::async_trait;
use zbus::Variant;
use zbus::Connection;

use super::buttons::{NoticeBus, Signal};
use crate::notify::{Notification, Urgency};

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

pub struct Dbus {
    conn: Connection,
}

impl Dbus {
    /// The session bus, or `None` (no bus: the plain notice of before).
    pub async fn connect() -> Option<Self> {
        Connection::session().await.ok().map(|conn| Self { conn })
    }

    /// The server's messages about notices, as they come (`signal` reads each). `None`: the bus refused the match.
    pub async fn messages(&self) -> Option<zbus::MessageStream> {
        let rule = format!("type='signal',interface='{DEST}',path='{PATH}'");
        zbus::MessageStream::for_match_rule(rule.as_str(), &self.conn, None).await.ok()
    }
}

/// The signal a message of the server is: a button pressed, or a notice closed.
pub fn signal(m: &zbus::Message) -> Option<Signal> {
    let header = m.header();
    match header.member()?.as_str() {
        "ActionInvoked" => m.body().deserialize::<(u32, String)>().ok().map(|(id, key)| Signal::Action { id, key }),
        "NotificationClosed" => m.body().deserialize::<(u32, u32)>().ok().map(|(id, _)| Signal::Closed { id }),
        _ => None,
    }
}

fn urgency(u: Urgency) -> u8 {
    match u {
        Urgency::Low => 0,
        Urgency::Normal => 1,
        Urgency::Critical => 2,
    }
}

#[async_trait]
impl NoticeBus for Dbus {
    async fn has_actions(&self) -> bool {
        let reply = self.conn.call_method(Some(DEST), PATH, Some(DEST), "GetCapabilities", &()).await;
        reply.ok().and_then(|m| m.body().deserialize::<Vec<String>>().ok()).is_some_and(|caps| caps.iter().any(|c| c == "actions"))
    }

    async fn show(&self, n: &Notification, actions: &[(&str, &str)]) -> Option<u32> {
        let flat: Vec<&str> = actions.iter().flat_map(|(key, label)| [*key, *label]).collect();
        let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
        hints.insert("urgency", Variant::U8(urgency(n.urgency)));
        let body = ("KAgent", 0u32, "", n.title.as_str(), n.body.as_str(), flat, hints, -1i32);
        let reply = self.conn.call_method(Some(DEST), PATH, Some(DEST), "Notify", &body).await;
        reply.map_err(|e| tracing::warn!("the notice with buttons was not shown: {e}")).ok().and_then(|m| m.body().deserialize::<u32>().ok())
    }

    async fn close(&self, id: u32) {
        let _ = self.conn.call_method(Some(DEST), PATH, Some(DEST), "CloseNotification", &(id,)).await;
    }
}
