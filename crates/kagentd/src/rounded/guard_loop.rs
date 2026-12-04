//! When the corner guard looks for the window (footprint.md R4, part 0). The old loop asked
//! `AppWindows::window_id_cached` once a second whether or not a window existed, and with none each ask
//! scanned the X windows (about 100 requests a second at idle). Now nothing runs while there is
//! nothing to guard: the loop sleeps on a notification the daemon sends when it starts the
//! window, adopts one or changes its mode. It scans for a window only while the
//! widget (the one window with a mask) should exist, and then with a backoff that ends.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use crate::appwin::Mode;

pub type Fut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// While the widget exists its shape is compared once a second (the guard thread fixes the rest at once).
pub const TICK: Duration = Duration::from_secs(1);
/// The waits between scans for a widget that is expected but not found; after the last the loop sleeps until it is told of a change.
pub const BACKOFF: [u64; 5] = [1, 2, 4, 8, 16];

/// What the loop needs of the windows (the seam of the test).
pub trait Windows: Send + Sync {
    fn mode(&self) -> Mode;
    /// The window id the daemon already knows (no scan).
    fn known_id(&self) -> Option<String>;
    /// One scan of the X windows.
    fn look(&self) -> Fut<Option<String>>;
    /// The window is gone: drop the id.
    fn forget(&self);
    fn changed(&self) -> Arc<Notify>;
}

/// Wait for a change, or for `limit` when there is one. True when told of a change.
async fn wait(w: &dyn Windows, limit: Option<Duration>) -> bool {
    let notify = w.changed();
    match limit {
        Some(d) => tokio::select! { _ = notify.notified() => true, _ = tokio::time::sleep(d) => false },
        None => {
            notify.notified().await;
            true
        }
    }
}

/// The loop. `step(id, mode)` brings the shape in line and keeps the guard thread; `None` means the window is gone.
pub async fn run<W: Windows>(w: &W, mut step: impl FnMut(String, Mode) -> Fut<Option<()>>) {
    let mut tries = 0usize;
    loop {
        let mode = w.mode();
        let mut id = w.known_id();
        if id.is_none() && mode == Mode::Compact && tries < BACKOFF.len() {
            id = w.look().await;
            if id.is_none() {
                let d = Duration::from_secs(BACKOFF[tries]);
                tries += 1;
                if wait(w, Some(d)).await {
                    tries = 0;
                }
                continue;
            }
        }
        let Some(id) = id else {
            // Nothing to guard: sleep until the daemon says something changed.
            wait(w, None).await;
            tries = 0;
            continue;
        };
        tries = 0;
        if step(id, mode).await.is_none() {
            w.forget();
            // A widget that vanished is looked for again with the backoff; in another mode the loop waits.
            if mode != Mode::Compact {
                wait(w, None).await;
            }
            continue;
        }
        // The widget's maximized state is read while it exists; the main window and the tray need one check per change.
        wait(w, if mode == Mode::Compact { Some(TICK) } else { None }).await;
    }
}

#[cfg(test)]
mod tests;
