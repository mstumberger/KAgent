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
    read(&program, std::env::var("XDG_SESSION_ID").ok().as_deref()).await
}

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

/// Ask `program` (a `loginctl`): the session in `session_env` if it is a plain id, else the user's `Display` session; the session must be
/// this user's and graphical (`x11`, `wayland`, `mir`): any other, or no answer, is `None`. At most `WITHIN`.
pub async fn read(program: &Path, session_env: Option<&str>) -> Option<bool> {
    tokio::time::timeout(WITHIN, async {
        let uid = std::fs::metadata("/proc/self").ok().map(|m| std::os::unix::fs::MetadataExt::uid(&m))?.to_string();
        let id = match session_env.and_then(crate::listen_start::login::session_id) {
            Some(id) => id,
            None => crate::listen_start::login::session_id(&ask(program, &["show-user", &uid, "-p", "Display", "--value"]).await?)?,
        };
        let prop = |p: &'static str| {
            let id = id.clone();
            async move { ask(program, &["show-session", &id, "-p", p, "--value"]).await }
        };
        if prop("User").await?.trim() != uid || !matches!(prop("Type").await?.trim(), "x11" | "wayland" | "mir") {
            return None;
        }
        match prop("LockedHint").await?.trim() {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        }
    })
    .await
    .ok()
    .flatten()
}
