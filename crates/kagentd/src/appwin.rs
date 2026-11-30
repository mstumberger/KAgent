//! KAgent's own window (no Tauri needed): ONE app window of a Chromium-family browser
//! (own profile, class `kagent-app`) that switches between three states without
//! reloading, so a voice session keeps running (shell.md section 10):
//! - `compact`: the small orb widget, frameless, above all windows, on every desktop,
//!   out of the taskbar, where the user last put it (default: bottom-right);
//! - `full`: the main window with the system frame: the window manager moves and resizes it;
//! - `hidden`: minimized to the tray (voice keeps listening).
//! KDE: KWin scripts; other X11 desktops: wmctrl/xdotool.

mod layout;
pub(crate) mod scope;
pub mod ticket;

pub use layout::*;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::platform::{desktop, Desktop};
use kagent_core::tool::ToolContext;
use kagent_core::tools::exec::exec;
use kagent_core::tools::xdg::which;
use serde::{Deserialize, Serialize};

const BINARIES: [&str; 7] = ["brave-browser", "brave", "google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"];
pub const CLASS: &str = "kagent-app";
pub const COMPACT: (u32, u32) = (340, 460);
pub const FULL: (u32, u32) = (1200, 820);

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
        }
    }

    /// The tickets of this daemon's windows (also for a launcher: `POST /api/ui/ticket`).
    pub fn tickets(&self) -> &Arc<ticket::Tickets> {
        &self.tickets
    }

    /// The command line that starts the window (pure apart from the ticket it makes; tested): the address
    /// carries a one-time ticket, never the token.
    pub fn command_line(&self, bin: &str, query: &str, hash: &str, under_systemd: bool, systemd_run: Option<&Path>) -> Vec<String> {
        let profile = self.data.join("app-profile");
        let url = window_url(self.port, query, &self.tickets.issue(std::time::Instant::now()), hash);
        scope::in_own_scope(argv(bin, &profile, &url, query.contains("compact")), under_systemd, systemd_run)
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

    /// Start following the real mouse pointer (X11 coordinates) and move or resize the
    /// window by its offset from the start, until `drag_stop` (pointer up in the page)
    /// or 20 s. Browser screen coordinates are not used: on multi-monitor layouts they
    /// do not match X11's.
    pub async fn drag_start(self: &std::sync::Arc<Self>, kind: DragKind) {
        use std::sync::atomic::Ordering;
        let generation = self.drag_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(id) = self.fast_id().await else { return };
        let c = ctx();
        let Some(m0) = exec(&c, &["xdotool", "getmouselocation", "--shell"]).run().await.ok().and_then(|r| parse_mouse(&r.stdout)) else { return };
        let Some(g0) = exec(&c, &["xwininfo", "-id", &id]).run().await.ok().and_then(|r| parse_xwininfo(&r.stdout)) else { return };
        let me = self.clone();
        tokio::spawn(async move {
            let c = ctx();
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            let mut last = m0;
            while me.drag_gen.load(Ordering::SeqCst) == generation && std::time::Instant::now() < deadline {
                if let Some(m) = exec(&c, &["xdotool", "getmouselocation", "--shell"]).run().await.ok().and_then(|r| parse_mouse(&r.stdout)) {
                    if m != last {
                        last = m;
                        let (dx, dy) = (m.0 - m0.0, m.1 - m0.1);
                        let argv: Vec<String> = match kind {
                            DragKind::Move => vec!["xdotool".into(), "windowmove".into(), id.clone(), (g0.x + dx).to_string(), (g0.y + dy).to_string()],
                            DragKind::Resize { .. } => {
                                // The widget may be small; the full window keeps room for its header.
                                let min = if *me.mode.lock().unwrap() == Mode::Compact { (240, 280) } else { (560, 400) };
                                let g = resized(g0, dx, dy, kind, min);
                                let mut a: Vec<String> = vec!["xdotool".into(), "windowsize".into(), id.clone(), g.w.to_string(), g.h.to_string()];
                                if (g.x, g.y) != (g0.x, g0.y) {
                                    a.extend(["windowmove".into(), id.clone(), g.x.to_string(), g.y.to_string()]);
                                }
                                a
                            }
                        };
                        let _ = exec(&c, &argv).run().await;
                    }
                }
                tokio::time::sleep(Duration::from_millis(14)).await;
            }
        });
    }

    pub fn drag_stop(&self) {
        self.drag_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    async fn find_window(&self) -> Option<String> {
        // An X11 session: the client list and the classes over one kept connection (it was one `xprop` program per window).
        if let Some(found) = crate::tracker::x11::client_with_class(CLASS) {
            return found;
        }
        let c = ctx();
        let list = exec(&c, &["xprop", "-root", "_NET_CLIENT_LIST"]).run().await.ok()?;
        for id in kagent_core::tools::apps::parse_client_list(&list.stdout) {
            if let Ok(p) = exec(&c, &["xprop", "-id", &id, "WM_CLASS"]).run().await {
                if p.stdout.contains(&format!("\"{CLASS}\"")) {
                    return Some(id);
                }
            }
        }
        None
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

    async fn screen_size(&self) -> (u32, u32) {
        // Size of the X screen; good enough for a default place the user can drag elsewhere.
        let r = exec(&ctx(), &["xdpyinfo"]).run().await.map(|r| r.stdout).unwrap_or_default();
        r.lines()
            .find_map(|l| l.trim().strip_prefix("dimensions:"))
            .and_then(|d| d.split_whitespace().next())
            .and_then(|d| d.split_once('x'))
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .unwrap_or((1920, 1080))
    }

    /// Start the window. `query` e.g. `compact&listen=<marker>`.
    async fn launch(&self, query: &str, hash: &str) -> Result<(), String> {
        let Some(bin) = Self::browser() else {
            return Err("no Chromium-family browser (Brave, Chrome, Chromium, Edge) to host KAgent's window".into());
        };
        let profile = self.data.join("app-profile");
        let _ = std::fs::create_dir_all(&profile);
        if let Err(e) = grant_mic(&profile, &format!("http://127.0.0.1:{}", self.port)) {
            tracing::warn!("could not pre-allow the microphone: {e}");
        }
        if let Err(e) = prefer_system_frame(&profile) {
            tracing::warn!("could not ask for the system frame: {e}");
        }
        let a = self.command_line(&bin, query, hash, scope::under_systemd(), which("systemd-run").as_deref());
        let child = kagent_core::footprint::tokio_command(&a[0])
            .args(&a[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("{bin}: {e}"))?;
        *self.child.lock().unwrap() = Some(child);
        // Wait for the window to map (up to ~6 s).
        for _ in 0..24 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.window_id().await.is_some() {
                break;
            }
        }
        Ok(())
    }

    /// Put the window into a mode, starting it when needed. The caller also tells the
    /// page to switch its layout (`uiCommand layout`).
    pub async fn set_mode(&self, mode: Mode) -> Result<(), String> {
        self.set_mode_with(mode, None).await
    }

    /// `set_mode`, with `extra` added to the address of a window that is started (`listen=<marker>`, voice.md section 14).
    pub async fn set_mode_with(&self, mode: Mode, extra: Option<&str>) -> Result<(), String> {
        if !self.running().await {
            if mode == Mode::Hidden {
                return Ok(());
            }
            let q = if mode == Mode::Compact { "compact" } else { "" };
            let q = match extra {
                Some(extra) if q.is_empty() => extra.to_string(),
                Some(extra) => format!("{q}&{extra}"),
                None => q.to_string(),
            };
            self.launch(&q, "").await?;
        }
        let previous = *self.mode.lock().unwrap();
        // Leaving a visible mode: remember where the widget or the main window was (the main window with its frame).
        if previous != mode && previous != Mode::Hidden {
            if let Some(g) = self.geometry().await {
                match previous {
                    Mode::Compact if sane_compact(&g) => self.save(|s| s.compact = Some(g)),
                    Mode::Full => {
                        let framed = crate::rounded::frame_extents(&self.window_id_cached().await.unwrap_or_default()).map(|e| frame_geom(g, e)).unwrap_or(g);
                        if sane_full(&framed) {
                            self.save(|s| s.full = Some(framed));
                        }
                    }
                    _ => {}
                }
            }
        }
        let saved = self.saved();
        let place = match mode {
            Mode::Compact if previous != Mode::Compact => saved.compact.filter(sane_compact).map(Place::At).unwrap_or(Place::Default),
            Mode::Full if previous != Mode::Full => saved.full.filter(sane_full).map(Place::At).unwrap_or(Place::Default),
            _ => Place::Keep,
        };
        self.apply(mode, place).await;
        *self.mode.lock().unwrap() = mode;
        if mode != Mode::Hidden {
            *self.last_visible.lock().unwrap() = mode;
            self.save(|s| s.mode = Some(mode));
        }
        Ok(())
    }

    /// The window's client geometry (`xwininfo`; read when the mode changes, not per step).
    async fn geometry(&self) -> Option<Geom> {
        let id = self.window_id().await?;
        exec(&ctx(), &["xwininfo", "-id", &id]).run().await.ok().and_then(|r| parse_xwininfo(&r.stdout))
    }

    /// Daemon restart with the window still open: take its mode from `window.json` (from its size
    /// when none is stored) instead of changing it, and give it that mode's frame (a window of an
    /// older daemon was frameless in full mode too). Returns false when there is no window to adopt.
    pub async fn adopt_existing(&self) -> bool {
        let Some(id) = self.window_id().await else { return false };
        let c = ctx();
        let g = self.geometry().await;
        let hidden = exec(&c, &["xprop", "-id", &id, "_NET_WM_STATE"]).run().await.is_ok_and(|r| r.stdout.contains("_NET_WM_STATE_HIDDEN"));
        let visible = adopted_mode(self.saved().mode, g);
        *self.last_visible.lock().unwrap() = visible;
        let mode = if hidden { Mode::Hidden } else { visible };
        *self.mode.lock().unwrap() = mode;
        if mode != Mode::Hidden {
            self.apply(mode, Place::Keep).await;
        }
        true
    }

    /// Show again in the last visible mode (tray left click on a hidden window).
    pub async fn show(&self) -> Result<Mode, String> {
        let m = *self.last_visible.lock().unwrap();
        self.set_mode(m).await.map(|_| m)
    }

    /// Tray left click: hide when visible, show when hidden or not running.
    pub async fn toggle(&self) -> Result<Mode, String> {
        let visible = *self.mode.lock().unwrap() != Mode::Hidden && self.running().await;
        if visible {
            self.set_mode(Mode::Hidden).await.map(|_| Mode::Hidden)
        } else {
            self.show().await
        }
    }

    async fn apply(&self, mode: Mode, place: Place) {
        let c = ctx();
        if desktop() == Desktop::Kde {
            let _ = kagent_core::tools::apps::run_kwin_script(&c, &kwin_mode_script(mode, place)).await;
            return;
        }
        let (sw, sh) = self.screen_size().await;
        let geom = match (place, mode) {
            (Place::At(g), _) => Some(g),
            (Place::Default, Mode::Compact) => Some(default_compact(sw, sh)),
            (Place::Default, Mode::Full) => Some(centered_full(sw, sh)),
            _ => None,
        };
        let Some(id) = self.window_id().await else { return };
        // Other window managers: the Motif hint is the common way to ask for decorations or none.
        if mode != Mode::Hidden {
            let _ = exec(&c, &["xprop", "-id", &id, "-f", "_MOTIF_WM_HINTS", "32c", "-set", "_MOTIF_WM_HINTS", motif_hint(mode)]).run().await;
        }
        match mode {
            Mode::Hidden => {
                let _ = exec(&c, &["xdotool", "windowminimize", &id]).run().await;
            }
            m => {
                let state = if m == Mode::Compact { "add,above,sticky" } else { "remove,above,sticky" };
                let _ = exec(&c, &["wmctrl", "-i", "-r", &id, "-b", state]).run().await;
                if let Some(g) = geom {
                    let _ = exec(&c, &["wmctrl".to_string(), "-i".into(), "-r".into(), id.clone(), "-e".into(), format!("0,{},{},{},{}", g.x, g.y, g.w, g.h)]).run().await;
                }
                let _ = exec(&c, &["wmctrl", "-i", "-a", &id]).run().await;
            }
        }
    }

    pub fn close(&self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.start_kill();
        }
    }
}

#[cfg(test)]
mod tests;
