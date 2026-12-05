//! The one notice of a run (health.md section 9.3, point 5): a toast with a button, a desktop notification, Telegram when the owner's switch says
//! so, and held while the quiet hours last.

use std::path::PathBuf;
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

/// The notice held back by the quiet hours (one: a newer run replaces it). Bound to a file, it survives a daemon restart.
#[derive(Default)]
pub struct Held {
    text: Mutex<Option<String>>,
    file: Mutex<Option<PathBuf>>,
}

impl Held {
    /// Keep the notice in `path` from now on, and take back what an earlier run of the daemon left there.
    pub fn bind(&self, path: PathBuf) {
        let saved = std::fs::read_to_string(&path).ok().filter(|t| !t.trim().is_empty());
        let mut text = self.text.lock().unwrap();
        if text.is_none() {
            *text = saved;
        }
        *self.file.lock().unwrap() = Some(path);
    }

    fn set(&self, value: Option<String>) {
        *self.text.lock().unwrap() = value.clone();
        let Some(path) = self.file.lock().unwrap().clone() else { return };
        // Nothing held is an empty file (this folder removes no file: tests::the_run_has_no_way_to_apply_a_fix).
        let done = kagent_core::atomic::write_with(&path, value.unwrap_or_default().as_bytes(), kagent_core::atomic::Options::PRIVATE);
        if let Err(e) = done {
            tracing::warn!("the held health notice could not be saved: {e}");
        }
    }

    fn take(&self) -> Option<String> {
        let t = self.text.lock().unwrap().clone();
        if t.is_some() {
            self.set(None);
        }
        t
    }

    #[cfg(test)]
    pub fn peek(&self) -> Option<String> {
        self.text.lock().unwrap().clone()
    }
}

/// Announce the findings of a run: nothing when there are none.
pub async fn announce(out: &dyn Out, held: &Held, findings: &[Finding]) {
    if findings.is_empty() {
        return;
    }
    let text = notice_text(findings);
    if out.quiet() {
        held.set(Some(text));
        return;
    }
    held.set(None);
    show(out, &text).await;
}

/// The quiet hours ended: the held notice goes now. True when one did.
pub async fn release(out: &dyn Out, held: &Held) -> bool {
    if out.quiet() {
        return false;
    }
    let text = held.take();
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
