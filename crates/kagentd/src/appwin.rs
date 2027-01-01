//! KAgent's own window (no Tauri needed): ONE app window of a Chromium-family browser
//! (own profile, class `kagent-app`, `instance.rs`) that switches between three states without
//! reloading, so a voice session keeps running (shell.md section 10):
//! - `compact`: the small orb widget, frameless, above all windows, on every desktop,
//!   out of the taskbar, where the user last put it (default: bottom-right);
//! - `full`: the main window, frameless too: the page draws its bar (drag, maximize, close; shell.md section 10.9);
//! - `hidden`: minimized to the tray (voice keeps listening).
//!   KDE: KWin scripts; other X11 desktops: wmctrl/xdotool. With `footprint.windowHost` `tauri` the window is the Tauri host's
//!   (`tauri_host.rs`, shell.md section 10.11) and the daemon tells it the mode over its standard input instead.

pub mod drag;
pub(crate) mod card_notice;
pub(crate) mod apply;
pub(crate) mod browser_procs;
mod mode_ops;
pub(crate) mod closing;
mod fallback;
mod frameless;
mod host_events;
pub mod host_switch;
pub(crate) mod maximize;
pub(crate) mod ready;
mod show;
mod drag_x11;
mod launch;
mod layout;
pub mod lifecycle;
pub mod profile;
pub(crate) mod scope;
pub mod tauri_host;
pub mod ticket;
pub(crate) mod watch;

pub use layout::*;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::tool::ToolContext;
use kagent_core::tools::exec::exec;
use kagent_core::tools::xdg::which;
use serde::{Deserialize, Serialize};

const BINARIES: [&str; 7] = ["brave-browser", "brave", "google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"];
/// The class of this daemon's window: `kagent-app` for the owner's, one of its own for a daemon under `KAGENT_HOME` (`instance.rs`).
pub fn class() -> &'static str {
    crate::instance::window_class()
}
pub const COMPACT: (u32, u32) = (340, 460);
pub const FULL: (u32, u32) = (1200, 820);
/// The widget's corner radius (the X shape, `rounded.rs`).
pub const RADIUS: u16 = 14;
/// The widget's smallest size while it is resized.
const COMPACT_MIN: (u32, u32) = (240, 280);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Compact,
    Full,
    Hidden,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "compact" | "widget" => Some(Mode::Compact),
            "full" | "expand" => Some(Mode::Full),
            "hidden" | "hide" | "tray" => Some(Mode::Hidden),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Geom {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// `<data>/window.json`: where the widget and the main window were last, and the last visible mode.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    compact: Option<Geom>,
    #[serde(default)]
    full: Option<Geom>,
    #[serde(default)]
    mode: Option<Mode>,
}

pub struct AppWindows {
    data: PathBuf,
    /// One-time tickets that open the window (shell.md section 10.4): the token is never on a command line.
    tickets: Arc<ticket::Tickets>,
    port: u16,
    child: Mutex<Option<tokio::process::Child>>,
    pub mode: Mutex<Mode>,
    /// Mode before hiding, restored by "show".
    last_visible: Mutex<Mode>,
    /// X11 id of the window, cached for fast drag moves.
    cached_id: Mutex<Option<String>>,
    maximized: Mutex<bool>,
    /// Running drag/resize: generation counter, bumped to stop the follower task.
    drag_gen: std::sync::atomic::AtomicU64,
    /// A drag of the widget runs: the shape guard keeps its hands off (shell.md section 10.3).
    dragging: std::sync::atomic::AtomicBool,
    /// Wakes the running drag for the page's stop.
    waker: Mutex<Option<drag_x11::Waker>>,
    /// Told when the window is started, adopted, changes mode or ends: what wakes the corner guard (`rounded.rs`).
    changed: Arc<tokio::sync::Notify>,
    /// The same news for the lifecycle loop (`closing.rs`): a `Notify` wakes one waiter, and two loops wait.
    lifecycle_changed: Arc<tokio::sync::Notify>,
    /// Since when the window is hidden (`None` while it is shown or gone): what the lifecycle counts from (`closing.rs`).
    hidden_since: Mutex<Option<tokio::time::Instant>>,
    /// `footprint.windowKeepWarm`, `windowCloseAfterSecs`, `windowFlags`.
    policy: Mutex<lifecycle::Policy>,
    /// The window is invisible until its page is ready (`ready.rs`, `show.rs`).
    gate: Mutex<ready::Gate>,
    gate_wake: tokio::sync::Notify,
    /// Opacity 1 or 0 of the window (`show.rs`).
    visibility: show::Visibility,
    /// `true` while `close_browser` runs: a show waits for it to end (`closing.rs`).
    closing: tokio::sync::watch::Sender<bool>,
    /// The KWin script that keeps the window's border off, loaded for the life of the window (`watch.rs`).
    keeper: Mutex<Option<kagent_core::tools::apps::LoadedScript>>,
    /// The standard input of the Tauri host while it runs (`tauri_host.rs`); `None` for the browser's window.
    host_in: tokio::sync::Mutex<Option<tokio::process::ChildStdin>>,
    /// Which host the reader of the host's output belongs to (it counts up at every start; `host_events.rs`).
    host_gen: std::sync::atomic::AtomicU64,
    /// The host was just started with its mode and place in the first line: the first `apply` has nothing to add.
    fresh: std::sync::atomic::AtomicBool,
    /// This window as an `Arc`, for the reader of the host's output (set by `watch_host`).
    me: std::sync::OnceLock<std::sync::Weak<AppWindows>>,
    /// How the Tauri host's starts went: two quick ends in a row put the way back in force (`fallback.rs`, shell.md section 10.14).
    health: Mutex<fallback::Health>,
    /// The host the daemon asked to quit last (its end is not a failure).
    quit_gen: std::sync::atomic::AtomicU64,
    /// Told when the window goes out of sight (`when_out_of_sight`).
    out_of_sight: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Where the toast of the way back goes (`set_notices`).
    notices: std::sync::OnceLock<tokio::sync::broadcast::Sender<kagent_core::protocol::AgentEvent>>,
    /// One switch of the window at a time, with the layout command that goes with it (`switching`).
    switch: tokio::sync::Mutex<()>,
    /// Tests never start a browser: the launches that would have been made.
    #[cfg(test)]
    browser_launches: std::sync::atomic::AtomicU32,
}

fn ctx() -> ToolContext {
    ToolContext::standalone(Duration::from_secs(5), 64_000)
}

impl AppWindows {
    pub fn new(data: &Path, port: u16) -> Self {
        Self {
            data: data.to_path_buf(),
            tickets: Arc::default(),
            port,
            child: Mutex::new(None),
            mode: Mutex::new(Mode::Hidden),
            last_visible: Mutex::new(Mode::Compact),
            cached_id: Mutex::new(None),
            maximized: Mutex::new(false),
            drag_gen: std::sync::atomic::AtomicU64::new(0),
            dragging: std::sync::atomic::AtomicBool::new(false),
            waker: Mutex::new(None),
            changed: Arc::default(),
            lifecycle_changed: Arc::default(),
            hidden_since: Mutex::new(None),
            policy: Mutex::new(lifecycle::Policy::default()),
            gate: Mutex::new(ready::Gate::default()),
            gate_wake: tokio::sync::Notify::new(),
            visibility: show::kwin_visibility(),
            closing: tokio::sync::watch::channel(false).0,
            keeper: Mutex::new(None),
            host_in: tokio::sync::Mutex::new(None),
            host_gen: std::sync::atomic::AtomicU64::new(0),
            fresh: std::sync::atomic::AtomicBool::new(false),
            me: std::sync::OnceLock::new(),
            health: Mutex::new(fallback::Health::default()),
            quit_gen: std::sync::atomic::AtomicU64::new(0),
            out_of_sight: std::sync::OnceLock::new(),
            notices: std::sync::OnceLock::new(),
            switch: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            browser_launches: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Held for a whole switch (the mode and the page's layout command): two quick calls would otherwise both read the layout the window had
    /// before either finished, take the second for no change, and let the window resize in the open (shell.md section 10.14).
    pub async fn switching(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.switch.lock().await
    }

    /// Whether a drag of the widget runs (the shape guard is paused meanwhile).
    pub fn dragging(&self) -> bool {
        self.dragging.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The tickets of this daemon's windows (also for a launcher: `POST /api/ui/ticket`).
    pub fn tickets(&self) -> &Arc<ticket::Tickets> {
        &self.tickets
    }

    /// The command line that starts the window (pure apart from the ticket it makes; tested): the address
    /// carries a one-time ticket, never the token.
    pub fn command_line(&self, bin: &str, query: &str, hash: &str, under_systemd: bool, systemd_run: Option<&Path>) -> Vec<String> {
        let profile = profile::path(&self.data);
        let url = window_url(self.port, query, &self.tickets.issue(std::time::Instant::now()), hash);
        scope::in_own_scope(argv(bin, &profile, &url, query.contains("compact"), self.policy().flags), under_systemd, systemd_run)
    }

    fn saved_path(&self) -> PathBuf {
        self.data.join("window.json")
    }
    fn saved(&self) -> Saved {
        std::fs::read(self.saved_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, change: impl FnOnce(&mut Saved)) {
        let mut s = self.saved();
        change(&mut s);
        let _ = std::fs::write(self.saved_path(), serde_json::to_vec(&s).unwrap_or_default());
    }

    /// The mode the window is in.
    pub fn current_mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }

    fn browser() -> Option<String> {
        BINARIES.iter().find_map(|b| which(b)).map(|p| p.display().to_string())
    }

    /// X11 id of the app window (also one we did not start, e.g. after a daemon restart).
    pub async fn window_id(&self) -> Option<String> {
        let id = self.find_window().await;
        *self.cached_id.lock().unwrap() = id.clone();
        id
    }

    async fn fast_id(&self) -> Option<String> {
        let cached = self.cached_id.lock().unwrap().clone();
        match cached {
            Some(id) => Some(id),
            None => self.window_id().await,
        }
    }

    /// The window id the daemon already knows (no scan).
    pub fn known_id(&self) -> Option<String> {
        self.cached_id.lock().unwrap().clone()
    }

    /// The window is gone: drop its id.
    pub fn forget_id(&self) {
        *self.cached_id.lock().unwrap() = None;
    }

    /// What the corner guard sleeps on: a window was started, adopted, changed mode or closed.
    pub fn changed(&self) -> Arc<tokio::sync::Notify> {
        self.changed.clone()
    }

    /// Something about the window changed: wake both loops that sleep on it.
    pub(super) fn bump(&self) {
        self.changed.notify_one();
        self.lifecycle_changed.notify_one();
    }

    /// Window id for frequent callers (cached; re-scanned when unknown).
    pub async fn window_id_cached(&self) -> Option<String> {
        self.fast_id().await
    }

    pub fn is_maximized(&self) -> bool {
        *self.maximized.lock().unwrap()
    }

    /// Set the flag from what the window manager says: the desktop can maximize or
    /// restore the window too, and a maximized window outlives a daemon restart.
    pub fn set_maximized(&self, value: bool) {
        *self.maximized.lock().unwrap() = value;
    }

    async fn find_window(&self) -> Option<String> {
        find_window_by_class().await
    }

    /// The process id of the window's browser, when this daemon started it (`footprint.md` reads its scope).
    pub fn pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().and_then(|c| c.id())
    }

    pub async fn running(&self) -> bool {
        let ours = {
            let mut ch = self.child.lock().unwrap();
            if let Some(c) = ch.as_mut() {
                if !matches!(c.try_wait(), Ok(None)) {
                    *ch = None;
                }
            }
            ch.is_some()
        };
        ours || self.window_id().await.is_some()
    }
}

pub(crate) async fn find_window_by_class() -> Option<String> {
    // An X11 session: the client list and the classes over one kept connection (it was one `xprop` program per window).
    if let Some(found) = crate::tracker::x11::client_with_class(class()) {
        return found;
    }
    let c = ctx();
    let list = exec(&c, &["xprop", "-root", "_NET_CLIENT_LIST"]).run().await.ok()?;
    for id in kagent_core::tools::apps::parse_client_list(&list.stdout) {
        if let Ok(p) = exec(&c, &["xprop", "-id", &id, "WM_CLASS"]).run().await {
            if p.stdout.contains(&format!("\"{}\"", class())) {
                return Some(id);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
