//! The Tauri host (shell.md section 10.11): `kagent-window`, KAgent's own window, used instead of the browser when
//! `footprint.windowHost` is `tauri` and the program is installed. The daemon starts it in its own scope with NO argument
//! but its path, writes the address to open (with the one-time ticket) as the first line of its standard input, and then
//! one line per change: the mode, show, hide, quit (token-guard.md section 4.1: the ticket is on no command line and in no
//! environment). The pure parts are here; `launch_tauri` and the `AppWindows` glue follow.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::AsyncWriteExt;

use super::{fallback, launch::launch_place, scope, window_url, AppWindows, Geom, Mode, Place};

/// The host's program name (next to `kagentd`, else on the PATH).
pub const BINARY: &str = "kagent-window";

/// `footprint.windowHost`: which program shows the window. The browser until T4 of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowHost {
    #[default]
    Browser,
    Tauri,
}

/// What hosts the window this time (pure, tested).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chosen {
    Browser,
    Tauri(PathBuf),
    /// `tauri` was asked for and no `kagent-window` is installed: the browser, and one log line.
    BrowserInstead,
}

pub fn choose(setting: WindowHost, found: Option<PathBuf>) -> Chosen {
    match (setting, found) {
        (WindowHost::Browser, _) => Chosen::Browser,
        (WindowHost::Tauri, Some(bin)) => Chosen::Tauri(bin),
        (WindowHost::Tauri, None) => Chosen::BrowserInstead,
    }
}

/// `kagent-window` next to this program, else on the PATH, else in `~/.local/bin` (where `desktop-integrate.sh` links it).
pub fn find(exe_dir: Option<&Path>, on_path: impl Fn(&str) -> Option<PathBuf>, home: Option<&Path>) -> Option<PathBuf> {
    exe_dir
        .map(|d| d.join(BINARY))
        .filter(|p| p.is_file())
        .or_else(|| on_path(BINARY))
        .or_else(|| home.map(|h| h.join(".local/bin").join(BINARY)).filter(|p| p.is_file()))
}

/// The host's WebKit profile (its local storage holds the token, as the browser's profile does).
pub fn profile(data: &Path) -> PathBuf {
    data.join("window-profile")
}

/// Make the profile folder, readable by the owner only (its local storage holds the token). An existing folder is tightened too.
pub fn ensure_profile(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// The command line: the program and nothing else, in a scope of its own under systemd.
pub fn command_line(bin: &Path, under_systemd: bool, systemd_run: Option<&Path>) -> Vec<String> {
    scope::in_own_scope(vec![bin.display().to_string()], under_systemd, systemd_run)
}

fn place_of(place: Place) -> Option<Geom> {
    match place {
        Place::At(g) => Some(g),
        Place::Keep | Place::Default => None,
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Full => "full",
        Mode::Compact | Mode::Hidden => "compact",
    }
}

/// The first line: what to open (pure, tested). It holds the ticket: it goes to the host's standard input and nowhere else.
pub fn open_line(url: &str, mode: Mode, place: Place, data_dir: &Path) -> String {
    let mut v = json!({"cmd": "open", "url": url, "mode": mode_name(mode), "dataDir": data_dir.display().to_string()});
    if let Some(g) = place_of(place) {
        v["place"] = json!(g);
    }
    format!("{v}\n")
}

/// The lines for a mode change of a running window (none when nothing changes; pure, tested). `veil`: the page's layout changes
/// with the mode, so the host keeps the window see-through until the page says it painted the new layout and `show` comes
/// (shell.md section 10.13).
pub fn change_lines(mode: Mode, place: Place, veil: bool, shown_now: bool) -> Vec<String> {
    if mode == Mode::Hidden {
        return vec![line("hide")];
    }
    let mut out = Vec::new();
    if place != Place::Keep || veil {
        let mut v = json!({"cmd": "mode", "mode": mode_name(mode)});
        if let Some(g) = place_of(place) {
            v["place"] = json!(g);
        }
        if veil {
            v["veil"] = json!(true);
        }
        out.push(format!("{v}\n"));
    }
    if shown_now {
        out.push(line("show"));
    }
    out
}

pub fn line(cmd: &str) -> String {
    format!("{}\n", json!({"cmd": cmd}))
}

/// Hand the host its first line. A host that is already gone (a broken pipe) is an end at its start, not a failed start: it is
/// registered like any host and its closed output ends it, so it counts once and the second end gives the window to the browser
/// (shell.md section 10.14), whether it exited before or after it read the line. Never quote the line in an error: it holds the ticket.
pub(super) async fn give_address<W: tokio::io::AsyncWrite + Unpin>(stdin: &mut W, line: &str) -> Result<(), String> {
    match stdin.write_all(line.as_bytes()).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => return Ok(()),
        Err(e) => return Err(format!("the window host did not take its address: {}", e.kind())),
    }
    let _ = stdin.flush().await;
    Ok(())
}

impl AppWindows {
    /// Which program hosts the window now (the setting, and whether `kagent-window` is installed).
    pub(super) fn chosen_host(&self) -> Chosen {
        if self.health.lock().unwrap().fell_back() {
            return Chosen::Browser;
        }
        choose(self.policy().host, self.find_host())
    }

    /// The installed host, if any (the settings screen asks too).
    pub fn find_host(&self) -> Option<PathBuf> {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        find(exe_dir.as_deref(), kagent_core::tools::xdg::which, dirs::home_dir().as_deref())
    }

    /// Whether the running window is the Tauri host's.
    pub(super) fn tauri_running(&self) -> bool {
        self.host_in.try_lock().map(|g| g.is_some()).unwrap_or(true)
    }

    /// Start the Tauri host: no argument but its path, the address on its standard input. The window is created invisible
    /// and shown when the page is ready (the gate of `ready.rs`, its timeout counting from now).
    pub(super) async fn launch_tauri(&self, bin: &Path, mode: Mode, query: &str, hash: &str, under_systemd: bool, systemd_run: Option<&Path>) -> Result<(), String> {
        let data_dir = profile(&self.data);
        if let Err(e) = ensure_profile(&data_dir) {
            tracing::warn!("window: the host's profile folder is not private: {e}");
        }
        let saved = self.saved();
        let url = window_url(self.port, query, &self.tickets.issue(std::time::Instant::now()), hash);
        let first = open_line(&url, mode, launch_place(mode, saved.compact, saved.full), &data_dir);
        let a = command_line(bin, under_systemd, systemd_run);
        let mut child = kagent_core::footprint::tokio_command(&a[0])
            .args(&a[1..])
            .stdin(std::process::Stdio::piped())
            // The host's output is read when the daemon registered itself for it (`watch_host`), else it goes nowhere.
            .stdout(if self.me.get().is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stderr(std::process::Stdio::null())
            .kill_on_drop(false)
            .spawn()
            .map_err(|e| format!("{}: {e}", bin.display()))?;
        let mut stdin = child.stdin.take().ok_or("the window host has no standard input")?;
        give_address(&mut stdin, &first).await?;
        let gen = self.host_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        if let (Some(out), Some(me)) = (child.stdout.take(), self.me.get().and_then(std::sync::Weak::upgrade)) {
            me.pump(gen, out);
        }
        *self.child.lock().unwrap() = Some(child);
        self.health.lock().unwrap().started(std::time::Instant::now());
        *self.host_in.lock().await = Some(stdin);
        self.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
        self.gate.lock().unwrap().hold();
        self.window_seen();
        self.bump();
        Ok(())
    }

    /// One line to the running host; a host that is gone drops its pipe.
    pub(super) async fn tell_host(&self, text: &str) {
        let mut g = self.host_in.lock().await;
        if let Some(stdin) = g.as_mut() {
            if stdin.write_all(text.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                *g = None;
            }
        }
    }

    /// The mode change of a running host window (instead of the KWin scripts of the browser's window).
    pub(super) async fn apply_tauri(&self, mode: Mode, place: Place) {
        // A host just started was given its mode and place in its first line.
        if self.fresh.swap(false, std::sync::atomic::Ordering::SeqCst) && mode != Mode::Hidden {
            return;
        }
        // The page's layout changes when the mode does (`last_visible` is the layout it has now): the window is kept see-through
        // until the page painted the new one. The caller sends the page its `layout` command and starts the wait for its `ready`
        // (`spawn_show`); the gate's timeout shows the window anyway.
        let veil = mode != Mode::Hidden && mode != *self.last_visible.lock().unwrap();
        if veil {
            let mut g = self.gate.lock().unwrap();
            g.hold_for(mode);
            g.seen(std::time::Instant::now());
        }
        let shown_now = mode != Mode::Hidden && !self.gate.lock().unwrap().is_held();
        for l in change_lines(mode, place, veil, shown_now) {
            self.tell_host(&l).await;
        }
    }

    /// The host ended (killed, crashed, or quit): its pipe, process and gate are let go and the window is hidden, so the next show
    /// starts a new host where the old one was (`window.json` has its place). A reader of an older host does nothing.
    pub(super) async fn host_ended(&self, gen: u64) {
        if self.host_gen.load(std::sync::atomic::Ordering::SeqCst) != gen {
            return;
        }
        let wanted = self.current_mode();
        let asked = self.quit_gen.load(std::sync::atomic::Ordering::SeqCst) == gen;
        let verdict = self.health.lock().unwrap().ended(std::time::Instant::now(), asked);
        *self.host_in.lock().await = None;
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.start_kill();
        }
        *self.mode.lock().unwrap() = Mode::Hidden;
        *self.hidden_since.lock().unwrap() = None;
        if wanted != Mode::Hidden {
            self.went_out_of_sight();
        }
        self.open_gate();
        self.forget_id();
        self.bump();
        tracing::info!("window: the host ended");
        if verdict == fallback::Verdict::FallBack {
            self.announce_fallback();
            self.reopen_in_browser(wanted).await;
        }
    }

    /// The gate opened (the page is ready, or the timeout ended): `show` to the host, else the KWin opacity script.
    pub(super) async fn make_visible(&self) {
        if self.tauri_running() {
            self.tell_host(&line("show")).await;
        } else {
            (self.visibility)(true).await;
        }
    }

    /// The end of the host: `quit`, and its pipe closed (a host whose input ends ends too).
    pub(super) async fn quit_host(&self) -> bool {
        let had = self.host_in.lock().await.is_some();
        if had {
            self.quit_gen.store(self.host_gen.load(std::sync::atomic::Ordering::SeqCst), std::sync::atomic::Ordering::SeqCst);
            self.tell_host(&line("quit")).await;
            *self.host_in.lock().await = None;
        }
        had
    }
}

#[cfg(test)]
#[path = "tauri_host_tests.rs"]
mod tests;
