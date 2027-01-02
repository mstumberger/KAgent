//! The desktop's notification server on the session bus (the Desktop Notifications Specification, `org.freedesktop.Notifications`;
//! from documentation, not recorded): `GetCapabilities`, `Notify`, `CloseNotification`, and the signals `ActionInvoked` and
//! `NotificationClosed`. Never used by a test: the tests have a fake bus, and a test daemon (`KAGENT_NO_NOTIFY`) connects to no bus.

use std::collections::HashMap;

use async_trait::async_trait;
use serde::Serialize;
use zbus::zvariant::DynamicType;
use zbus::{Connection, Variant};

use super::buttons::{NoticeBus, Signal, CALL_WAIT};
use crate::notify::{Notification, Urgency};

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const BUS: &str = "org.freedesktop.DBus";

pub struct Dbus {
    conn: Connection,
}

impl Dbus {
    /// The session bus, or `None` (no bus, or none within `CALL_WAIT`: the plain notice of before).
    pub async fn connect() -> Option<Self> {
        tokio::time::timeout(CALL_WAIT, Connection::session()).await.ok()?.ok().map(|conn| Self { conn })
    }

    /// A method call, waiting at most `CALL_WAIT`.
    async fn call<B: Serialize + DynamicType>(&self, dest: &str, path: &str, method: &str, body: &B) -> Option<zbus::Message> {
        let call = self.conn.call_method(Some(dest), path, Some(dest), method, body);
        match tokio::time::timeout(CALL_WAIT, call).await {
            Ok(Ok(m)) => Some(m),
            Ok(Err(e)) => {
                tracing::debug!("notification server: {method}: {e}");
                None
            }
            Err(_) => {
                tracing::warn!("notification server: {method} got no answer in {} s", CALL_WAIT.as_secs());
                None
            }
        }
    }

    /// The unique name that owns `org.freedesktop.Notifications` now; `None`: nobody.
    pub async fn owner(&self) -> Option<String> {
        self.call(BUS, "/org/freedesktop/DBus", "GetNameOwner", &(DEST,)).await?.body().deserialize::<String>().ok()
    }

    /// The server's messages about notices, as they come (`signal` reads each). `None`: the bus refused the match.
    pub async fn messages(&self) -> Option<zbus::MessageStream> {
        let rule = format!("type='signal',interface='{DEST}',path='{PATH}'");
        zbus::MessageStream::for_match_rule(rule.as_str(), &self.conn, None).await.ok()
    }

    /// The bus's word that `org.freedesktop.Notifications` changed owner (`owner_change` reads each).
    pub async fn owner_changes(&self) -> Option<zbus::MessageStream> {
        let rule = format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{DEST}'");
        zbus::MessageStream::for_match_rule(rule.as_str(), &self.conn, None).await.ok()
    }
}

/// The sender and the signal a message about notices is: a button pressed, or a notice closed.
pub fn signal(m: &zbus::Message) -> Option<(String, Signal)> {
    let header = m.header();
    let sender = header.sender()?.to_string();
    let signal = match header.member()?.as_str() {
        "ActionInvoked" => m.body().deserialize::<(u32, String)>().ok().map(|(id, key)| Signal::Action { id, key }),
        "NotificationClosed" => m.body().deserialize::<(u32, u32)>().ok().map(|(id, _)| Signal::Closed { id }),
        _ => None,
    }?;
    Some((sender, signal))
}

/// The new owner of `org.freedesktop.Notifications` (`Some(None)`: nobody) from a `NameOwnerChanged` the bus itself sent.
pub fn owner_change(m: &zbus::Message) -> Option<Option<String>> {
    let header = m.header();
    if header.sender()?.as_str() != BUS {
        return None;
    }
    let (name, _old, new) = m.body().deserialize::<(String, String, String)>().ok()?;
    (name == DEST).then(|| (!new.is_empty()).then_some(new))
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
        let reply = self.call(DEST, PATH, "GetCapabilities", &()).await;
        reply.and_then(|m| m.body().deserialize::<Vec<String>>().ok()).is_some_and(|caps| caps.iter().any(|c| c == "actions"))
    }

    async fn show(&self, n: &Notification, actions: &[(&str, &str)]) -> Option<u32> {
        let flat: Vec<&str> = actions.iter().flat_map(|(key, label)| [*key, *label]).collect();
        let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
        hints.insert("urgency", Variant::U8(urgency(n.urgency)));
        // The body names the tool of the card, and a tool of an MCP server has a name its server chose: text, never markup.
        let text = kagent_core::desktop_note::markup_text(&n.body);
        let body = ("KAgent", 0u32, "", n.title.as_str(), text.as_str(), flat, hints, -1i32);
        self.call(DEST, PATH, "Notify", &body).await.and_then(|m| m.body().deserialize::<u32>().ok())
    }

    async fn close(&self, id: u32) {
        let _ = self.call(DEST, PATH, "CloseNotification", &(id,)).await;
    }
}
