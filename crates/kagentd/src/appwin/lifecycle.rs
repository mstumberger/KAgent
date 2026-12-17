//! The window's life (footprint.md section 8): open, hidden, closed after a delay, reopened. A hidden window
//! used to be a minimized browser with all its processes (1.2 GB). Now the browser is closed once the window has been
//! hidden for `windowCloseAfterSecs` (default 0: at once; the owner decided on 2026-11-27 against a wait), unless
//! `windowKeepWarm` is on or a voice session still lives in the page (its audio is the page's until R6). Nothing
//! polls: the loop sleeps until the deadline or until the daemon says the window changed.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::Instant;

/// The settings the lifecycle reads (`footprint.windowKeepWarm`, `windowCloseAfterSecs`, `windowFlags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub keep_warm: bool,
    pub close_after: Duration,
    /// The memory flags of the plan on the browser's command line.
    pub flags: bool,
    /// `footprint.windowHost`: the browser or the Tauri host (shell.md section 10.11).
    pub host: super::tauri_host::WindowHost,
}

impl Default for Policy {
    fn default() -> Self {
        Self { keep_warm: false, close_after: Duration::ZERO, flags: true, host: super::tauri_host::WindowHost::Browser }
    }
}

/// How long a hidden window with a live voice session waits before the question is asked again.
pub const VOICE_RECHECK: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Nothing to do until the window changes.
    Nothing,
    /// Ask again after this long.
    Wait(Duration),
    /// Close the browser now.
    Close,
}

/// What to do now (pure, tested with an injected clock). `hidden_since` is `None` while the window is shown or gone.
pub fn decide(now: Instant, hidden_since: Option<Instant>, voice_active: bool, policy: &Policy) -> Decision {
    let Some(since) = hidden_since.filter(|_| !policy.keep_warm) else { return Decision::Nothing };
    let due = since + policy.close_after;
    if now < due {
        return Decision::Wait(due - now);
    }
    if voice_active { Decision::Wait(VOICE_RECHECK) } else { Decision::Close }
}

pub type Fut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What the loop needs of the window (the seam of the tests: a fake browser).
pub trait Host: Send + Sync {
    fn hidden_since(&self) -> Option<Instant>;
    fn voice_active(&self) -> bool;
    fn policy(&self) -> Policy;
    /// A browser is there to close.
    fn running(&self) -> Fut<bool>;
    /// Close the window's browser: the window manager's close request first, the process after a grace.
    fn close_browser(&self) -> Fut<()>;
    fn changed(&self) -> Arc<Notify>;
}

pub async fn run<H: Host>(h: &H) {
    loop {
        let notify = h.changed();
        match decide(Instant::now(), h.hidden_since(), h.voice_active(), &h.policy()) {
            Decision::Nothing => notify.notified().await,
            Decision::Wait(d) => tokio::select! { _ = notify.notified() => {}, _ = tokio::time::sleep(d) => {} },
            Decision::Close => {
                let running = h.running().await;
                tracing::info!("window: hidden for the delay, browser running: {running}");
                if running {
                    h.close_browser().await;
                }
                // Closed (or nothing to close): nothing more until the window is shown and hidden again.
                notify.notified().await;
            }
        }
    }
}

#[cfg(test)]
mod tests;
