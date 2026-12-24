//! The choice of the window's host on the screen and the way back (shell.md section 10.14): what Settings -> Desktop and apps ->
//! Window reads, the button "Switch now", and the toast and the browser when KAgent's own window ends twice at its start.

use std::sync::Arc;

use kagent_core::protocol::AgentEvent;
use serde::Serialize;
use serde_json::{json, Value};

use super::tauri_host::WindowHost;
use super::{AppWindows, Mode};

/// The exact commands that make the host and put it where the daemon finds it (docs/WINDOW.md).
pub const BUILD: &str = "cargo build --release --manifest-path window/Cargo.toml && scripts/desktop-integrate.sh";
/// What nobody has seen yet (T0 of the plan): said on the card.
pub const NOT_KNOWN: &str = "Not known yet: how it looks and whether it flickers on your graphics card and monitors, the echo with speakers, and the memory it uses. On Wayland hide and show were checked in a nested compositor only, and the widget is not kept above other windows there.";
/// The toast of the way back.
pub const FALLBACK_TOAST: &str = "KAgent's own window stopped twice at its start: the Brave window is open instead. Settings -> Desktop and apps -> Window has the switch.";

/// What `GET /api/ui/window-host` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub setting: WindowHost,
    pub installed: bool,
    /// What hosts the window now: `browser`, `tauri` or `none` (closed).
    pub using: &'static str,
    pub fell_back: bool,
    pub build: &'static str,
    pub not_known: &'static str,
}

impl AppWindows {
    /// Where the toast of the way back goes (called once at the start of the daemon).
    pub fn set_notices(&self, tx: tokio::sync::broadcast::Sender<AgentEvent>) {
        let _ = self.notices.set(tx);
    }

    /// Said once: a log line and a toast (the setting stays as it is).
    pub(super) fn announce_fallback(&self) {
        tracing::warn!("window: KAgent's own window ended twice within 30 s of its start; the browser opens the window from now on (footprint.windowHost is unchanged)");
        if let Some(tx) = self.notices.get() {
            let _ = tx.send(AgentEvent::keyed_notice("warn", FALLBACK_TOAST, "window-fallback"));
        }
    }

    /// The window that was wanted opens in the browser (the host ended and was not replaced).
    pub(super) async fn reopen_in_browser(&self, wanted: Mode) {
        if wanted == Mode::Hidden {
            return;
        }
        if let Err(e) = self.set_mode(wanted).await {
            tracing::warn!("window: the browser could not open the window instead: {e}");
            return;
        }
        if let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) {
            me.spawn_show();
        }
    }

    /// A test never opens a window on the desktop it runs on: it counts the launch instead (true), a real daemon never does (false).
    #[cfg(test)]
    pub(super) fn test_browser_launch(&self) -> bool {
        self.browser_launches.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        true
    }
    #[cfg(not(test))]
    pub(super) fn test_browser_launch(&self) -> bool {
        false
    }

    pub async fn host_status(&self) -> Status {
        let using = if self.tauri_running() {
            "tauri"
        } else if self.running().await {
            "browser"
        } else {
            "none"
        };
        Status { setting: self.policy().host, installed: self.find_host().is_some(), using, fell_back: self.health.lock().unwrap().fell_back(), build: BUILD, not_known: NOT_KNOWN }
    }

    /// "Switch now": the way back is out of force and an open window is closed, to be opened again by the caller in the mode
    /// returned (the other host, the page resumes). `None`: no window was open, the choice applies at the next opening.
    pub async fn prepare_switch(&self) -> Option<Mode> {
        self.health.lock().unwrap().reset();
        let mode = self.current_mode();
        if mode == Mode::Hidden || !self.running().await {
            return None;
        }
        // Hiding saves where the window was (the browser's geometry); then the old host is closed.
        let _ = self.set_mode(Mode::Hidden).await;
        self.wait_closed().await;
        if self.running().await {
            self.close_browser().await;
        }
        Some(mode)
    }
}

pub mod http {
    use super::*;
    use crate::AppState;
    use axum::extract::State;
    use axum::Json;

    pub async fn status(State(st): State<Arc<AppState>>) -> Json<Value> {
        Json(serde_json::to_value(st.windows.host_status().await).unwrap_or(Value::Null))
    }

    pub async fn apply(State(st): State<Arc<AppState>>) -> Json<Value> {
        let reopened = st.windows.prepare_switch().await;
        if let Some(mode) = reopened {
            crate::tray::set_window(&st, mode).await;
        }
        Json(json!({"ok": true, "reopened": reopened.is_some(), "status": st.windows.host_status().await}))
    }
}

#[cfg(test)]
#[path = "host_switch_tests.rs"]
mod tests;
