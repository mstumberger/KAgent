//! The parts of `AppWindows` that keep the window invisible until its page is ready (`ready.rs`, shell.md section 10.8).

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kagent_core::platform::{desktop, Desktop};
use tokio::sync::Notify;

use super::ready::{Gate, Step};
use super::{ctx, watch, AppWindows};

/// Wait for the gate to release the window, then call `show` once. `now` is the clock (injected in tests).
pub(super) async fn run_gate<F, Fut>(gate: &Mutex<Gate>, wake: &Notify, now: impl Fn() -> Instant, show: F)
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = ()>,
{
    loop {
        let step = gate.lock().unwrap().step(now());
        match step {
            Step::Idle => return,
            Step::Show => {
                gate.lock().unwrap().open();
                show().await;
                return;
            }
            Step::Wait(d) => {
                // Not seen yet: look again in a second (the launch tells the gate when the window is there).
                let wait = d.unwrap_or(std::time::Duration::from_secs(1));
                let _ = tokio::time::timeout(wait, wake.notified()).await;
            }
        }
    }
}

impl AppWindows {
    /// Whether the window is kept invisible (only on KDE, where a script can do it).
    fn can_hold() -> bool {
        desktop() == Desktop::Kde
    }

    /// A launch starts: the watching script maps the window invisible, and the gate waits for the page.
    pub(super) fn hold_for_launch(&self) -> bool {
        let hold = Self::can_hold();
        if hold {
            self.gate.lock().unwrap().hold();
        }
        hold
    }

    /// The window exists (or the wait for it ended): the gate's timeout counts from now.
    pub(super) fn window_seen(&self) {
        self.gate.lock().unwrap().seen(Instant::now());
        self.gate_wake.notify_one();
    }

    /// A mode switch of a running window: invisible first, then the window changes, then the layout command, then the page's ready.
    pub(super) async fn hold_for_switch(&self) {
        if !Self::can_hold() {
            return;
        }
        {
            let mut g = self.gate.lock().unwrap();
            g.hold();
            g.seen(Instant::now());
        }
        (self.visibility)(false).await;
    }

    /// Nothing is held any more and the window is made visible (a failed launch only opens the gate).
    pub(super) fn open_gate(&self) {
        self.gate.lock().unwrap().open();
        self.gate_wake.notify_one();
    }

    /// `POST /api/ui/ready`: the page painted. Returns whether a window was held (nothing else changes).
    pub fn page_ready(&self) -> bool {
        let held = self.gate.lock().unwrap().ready();
        self.gate_wake.notify_one();
        held
    }

    /// After the layout command went to the page: wait for its ready (or the timeout) and show the window.
    pub fn spawn_show(self: &Arc<Self>) {
        if !self.gate.lock().unwrap().is_held() {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            run_gate(&this.gate, &this.gate_wake, Instant::now, || (this.visibility)(true)).await;
        });
    }

    /// A window of an older daemon may be invisible (the daemon ended while it held it): show it.
    pub(super) async fn show_now(&self) {
        if Self::can_hold() {
            (self.visibility)(true).await;
        }
    }
}

/// What makes the window visible or invisible: a KWin script (opacity 1 or 0). Tests put a recorder in its place.
pub(super) type Visibility = Box<dyn Fn(bool) -> super::lifecycle::Fut<()> + Send + Sync>;

pub(super) fn kwin_visibility() -> Visibility {
    Box::new(|visible| {
        Box::pin(async move {
            // A test never loads a script into the desktop it runs on, also when it forgot the recorder.
            if cfg!(test) {
                let _ = visible;
                return;
            }
            let _ = kagent_core::tools::apps::run_kwin_script(&ctx(), &watch::kwin_opacity_script(visible)).await;
        })
    })
}

#[cfg(test)]
#[path = "show_tests.rs"]
mod tests;
