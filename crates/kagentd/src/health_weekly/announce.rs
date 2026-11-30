//! The one notice of a run (health.md section 9.3, point 5): a toast with a button, a desktop notification, Telegram when the owner's switch says
//! so, and held while the quiet hours last.

use std::sync::Mutex;

use async_trait::async_trait;
use kagent_core::health::weekly::{notice_text, Finding};
use kagent_core::protocol::AgentEvent;

use crate::notify::{Channel, Notification, Urgency};

pub const KEY: &str = "health:weekly";

/// Where the notice goes; the daemon's is `check::Real`, a test has a fake.
#[async_trait]
pub trait Out: Send + Sync {
    fn event(&self, event: AgentEvent);
    async fn notify(&self, notification: Notification);
    /// `watchers.quietHours` hold notices now.
    fn quiet(&self) -> bool;
    /// `telegram.notifyAlerts` is on.
    fn telegram_goes(&self) -> bool;
}

/// The notice held back by the quiet hours (one: a newer run replaces it).
#[derive(Default)]
pub struct Held(Mutex<Option<String>>);

impl Held {
    #[cfg(test)]
    pub fn peek(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
}

/// Announce the findings of a run: nothing when there are none.
pub async fn announce(out: &dyn Out, held: &Held, findings: &[Finding]) {
    if findings.is_empty() {
        return;
    }
    let text = notice_text(findings);
    if out.quiet() {
        *held.0.lock().unwrap() = Some(text);
        return;
    }
    *held.0.lock().unwrap() = None;
    show(out, &text).await;
}

/// The quiet hours ended: the held notice goes now. True when one did.
pub async fn release(out: &dyn Out, held: &Held) -> bool {
    if out.quiet() {
        return false;
    }
    let text = held.0.lock().unwrap().take();
    match text {
        Some(t) => {
            show(out, &t).await;
            true
        }
        None => false,
    }
}

async fn show(out: &dyn Out, text: &str) {
    out.event(AgentEvent::keyed_notice("warn", text, KEY).with_action("Open", "/api/health/open", serde_json::json!({})));
    let mut channels = vec![Channel::Desktop];
    if out.telegram_goes() {
        channels.push(Channel::Telegram);
    }
    out.notify(Notification { title: "KAgent health check".into(), body: text.into(), urgency: Urgency::Normal, channels }).await;
}
