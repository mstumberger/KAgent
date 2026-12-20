//! Whether the screen is locked, for the daemon's microphone (voice-audio.md section 4, rule 5). It fails CLOSED: a state that cannot be
//! read (no `loginctl`, a non-zero exit, an empty or odd answer, no answer in 2 s) is `None`, and the callers treat `None` as locked.
//! `screen::live::is_locked` is the other readers' (it fails open: a watch or a screenshot may go on); the microphone may not.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The whole read, both questions, gets this long.
pub const WITHIN: Duration = Duration::from_secs(2);

/// `Some(true)` locked, `Some(false)` unlocked, `None` cannot be told.
pub async fn audio_locked() -> Option<bool> {
    // The tests say it themselves (the screen is locked while that file exists): they never look at the owner's session.
    if let Some(file) = crate::seams::seam("KAGENT_FAKE_LOCKED") {
        return Some(Path::new(&file).exists());
    }
    let program = loginctl()?;
    // The callers of one tick share one read.
    static LAST: std::sync::Mutex<Option<(std::time::Instant, Option<bool>)>> = std::sync::Mutex::new(None);
    if let Some((at, state)) = *LAST.lock().unwrap() {
        if at.elapsed() < CACHE {
            return state;
        }
    }
    let state = read(&program, std::env::var("XDG_SESSION_ID").ok().as_deref()).await;
    *LAST.lock().unwrap() = Some((std::time::Instant::now(), state));
    state
}

/// How long one read serves every caller.
const CACHE: Duration = Duration::from_secs(1);

/// `loginctl`: in a debug build only the one in the seam folder of the audio programs (never the real one), else the one in the system's
/// folders (`platform::trusted`, never `PATH`). Every caller of `loginctl` of the daemon uses this.
pub fn loginctl_program() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        let dir = crate::seams::seam(super::pw::SEAM)?;
        Some(Path::new(&dir).join("loginctl")).filter(|p| p.is_file())
    } else {
        match kagent_core::platform::trusted::find("loginctl") {
            kagent_core::platform::trusted::Found::Trusted(p) => Some(p),
            // Missing, or not the system's: the state cannot be read.
            _ => None,
        }
    }
}

fn loginctl() -> Option<PathBuf> {
    loginctl_program()
}

async fn ask(program: &Path, args: &[&str]) -> Option<String> {
    let mut c = kagent_core::footprint::tokio_command(program);
    c.args(args).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let out = c.output().await.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The properties `show-session` printed as `key=value` lines.
fn props(text: &str) -> std::collections::HashMap<&str, &str> {
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect()
}

/// The lock state of session `id` when it is this user's graphical session (`User` is `uid`, `Type` is `x11`, `wayland` or `mir`): one
/// `loginctl` process with the three properties together. `None` when it is another's, not graphical, gone, or odd.
async fn state(program: &Path, id: &str, uid: &str) -> Option<bool> {
    let text = ask(program, &["show-session", id, "-p", "User", "-p", "Type", "-p", "LockedHint"]).await?;
    let p = props(&text);
    if p.get("User") != Some(&uid) || !matches!(p.get("Type").copied(), Some("x11" | "wayland" | "mir")) {
        return None;
    }
    match p.get("LockedHint").copied() {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => None,
    }
}

/// Ask `program` (a `loginctl`): the session of `session_env` if it is a plain id and the owner's graphical session; else (a tty or ssh
/// session, a stale or gone one) the user's `Display` session. Anything else, or no answer within `WITHIN`, is `None`.
pub async fn read(program: &Path, session_env: Option<&str>) -> Option<bool> {
    tokio::time::timeout(WITHIN, async {
        let uid = std::fs::metadata("/proc/self").ok().map(|m| std::os::unix::fs::MetadataExt::uid(&m))?.to_string();
        let env = session_env.and_then(crate::listen_start::login::session_id);
        if let Some(locked) = match &env {
            Some(id) => state(program, id, &uid).await,
            None => None,
        } {
            return Some(locked);
        }
        let display = crate::listen_start::login::session_id(&ask(program, &["show-user", &uid, "-p", "Display", "--value"]).await?)?;
        if env.as_deref() == Some(display.as_str()) {
            return None;
        }
        state(program, &display, &uid).await
    })
    .await
    .ok()
    .flatten()
}
