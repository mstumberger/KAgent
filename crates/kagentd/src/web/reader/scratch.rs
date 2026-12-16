//! The reader browser's own temporary folder. Chrome makes folders and sockets in `$TMPDIR` (`.org.chromium.*`
//! and the like) and does not always remove them, a crash included. The reader gives each browser a folder of its
//! own as `TMPDIR` and removes it at every end: `Drop`, so a closed browser, a start that failed, a replaced dead
//! browser and a daemon that stops all clean it. A folder that a killed daemon left is swept at the next start.
//! A folder that a VISIBLE window still uses (its marker names the window's process, `.in-use-by`) is neither removed when the daemon
//! stops nor swept when the next one starts: it goes when the window is gone.
//! The path stays short: a unix socket path holds at most 108 bytes and Chrome adds `.org.chromium.Chromium.XXXXXX/SingletonSocket`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const PREFIX: &str = "kagr-";
/// Longest folder path: the socket names Chrome adds (about 50 bytes) must still fit in 108.
const MAX_LEN: usize = 50;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder removed when it is dropped.
#[derive(Debug)]
pub struct Scratch {
    path: PathBuf,
}

impl Scratch {
    /// A new folder (mode 0700) under `$XDG_RUNTIME_DIR`, else under the system temp folder, else under `/tmp`:
    /// the first whose path is short enough for a socket.
    pub fn new() -> Result<Scratch, String> {
        let mut bases: Vec<PathBuf> = Vec::new();
        if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_dir()) {
            bases.push(run);
        }
        bases.push(std::env::temp_dir());
        bases.push(PathBuf::from("/tmp"));
        let mut last = String::from("no folder for the browser's temporary files");
        for base in bases {
            match Scratch::in_base(&base) {
                Ok(s) => return Ok(s),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// A new folder directly under `base` (tests name their own base).
    pub fn in_base(base: &Path) -> Result<Scratch, String> {
        let name = format!("{PREFIX}{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = base.join(name);
        if path.as_os_str().len() > MAX_LEN {
            return Err(format!("{} is too long for the sockets of the browser", path.display()));
        }
        std::fs::create_dir(&path).map_err(|e| format!("the browser's temporary folder could not be made: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
        }
        Ok(Scratch { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The visible window `pid` uses this folder: while that process lives, neither a drop nor a sweep removes it.
    pub fn in_use_by(&self, pid: u32) {
        let _ = std::fs::write(self.path.join(MARKER), pid.to_string());
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !held_by_window(&self.path, window_alive) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// The marker a window leaves in its folder.
const MARKER: &str = ".in-use-by";

/// Whether the folder's marker names a window that `alive` says still runs.
fn held_by_window(folder: &Path, alive: impl Fn(u32) -> bool) -> bool {
    std::fs::read_to_string(folder.join(MARKER)).ok().and_then(|t| t.trim().parse::<u32>().ok()).is_some_and(alive)
}

/// A window of the reader runs as `pid`: the process is there and is one that was started with the reader window's class (a pid
/// that something else took over is not it).
pub fn window_alive(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|raw| String::from_utf8_lossy(&raw).contains("--class=KAgentReader"))
}

/// Remove the folders of daemons that no longer run (`alive` says whether a pid does). Returns how many.
pub fn sweep_stale(base: &Path, alive: impl Fn(u32) -> bool, window: impl Fn(u32) -> bool) -> usize {
    let Ok(entries) = std::fs::read_dir(base) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(rest) = name.strip_prefix(PREFIX) else { continue };
        let Some(pid) = rest.split('-').next().and_then(|p| p.parse::<u32>().ok()) else { continue };
        if pid != std::process::id() && !alive(pid) && entry.file_type().is_ok_and(|t| t.is_dir()) && !held_by_window(&entry.path(), &window) && std::fs::remove_dir_all(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// The default `alive`: a `/proc/<pid>` exists.
pub fn pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// The folders at the start of the daemon: the places `Scratch::new` may have used.
pub fn sweep_at_start() {
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute()) {
        sweep_stale(&run, pid_alive, window_alive);
    }
    sweep_stale(&std::env::temp_dir(), pid_alive, window_alive);
    sweep_stale(Path::new("/tmp"), pid_alive, window_alive);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_folder_is_gone_with_what_the_browser_put_in_it() {
        let base = tempfile::tempdir().unwrap();
        let s = Scratch::in_base(base.path()).unwrap();
        let path = s.path().to_path_buf();
        std::fs::create_dir_all(path.join(".org.chromium.Chromium.abc123")).unwrap();
        std::fs::write(path.join(".org.chromium.Chromium.abc123/SingletonSocket"), b"x").unwrap();
        assert!(path.is_dir());
        drop(s);
        assert!(!path.exists());
        assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0, "nothing is left in the base");
    }

    #[test]
    fn two_folders_differ_and_a_long_base_is_refused() {
        let base = tempfile::tempdir().unwrap();
        let (a, b) = (Scratch::in_base(base.path()).unwrap(), Scratch::in_base(base.path()).unwrap());
        assert_ne!(a.path(), b.path());
        let long = base.path().join("x".repeat(80));
        std::fs::create_dir(&long).unwrap();
        assert!(Scratch::in_base(&long).unwrap_err().contains("too long"));
    }

    #[test]
    fn the_default_path_leaves_room_for_a_socket() {
        let s = Scratch::new().unwrap();
        let socket = s.path().join(".org.chromium.Chromium.AbCdEf/SingletonSocket");
        assert!(socket.as_os_str().len() < 108, "{}", socket.display());
    }

    #[test]
    fn the_sweep_removes_only_folders_of_dead_daemons() {
        let base = tempfile::tempdir().unwrap();
        for name in ["kagr-4000000-0", "kagr-4000001-3", "kagr-notapid-1", "other-folder"] {
            std::fs::create_dir(base.path().join(name)).unwrap();
        }
        let own = Scratch::in_base(base.path()).unwrap();
        let n = sweep_stale(base.path(), |pid| pid == 4000001, |_| false);
        assert_eq!(n, 1);
        assert!(!base.path().join("kagr-4000000-0").exists());
        assert!(base.path().join("kagr-4000001-3").exists(), "a live daemon's folder stays");
        assert!(base.path().join("kagr-notapid-1").exists() && base.path().join("other-folder").exists());
        assert!(own.path().exists(), "this daemon's own folder stays");
    }

    /// A window that outlives the daemon: `sh` with the window's class on its command line stands in for the browser.
    fn window() -> std::process::Child {
        let mut child = std::process::Command::new("sh").args(["-c", "while :; do sleep 1; done", "--class=KAgentReader"]).spawn().unwrap();
        let mut up = false;
        for _ in 0..100 {
            up = window_alive(child.id());
            if up {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !up {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the stand-in window did not start");
        }
        child
    }

    #[test]
    fn a_folder_a_visible_window_still_uses_stays_when_the_daemon_stops_and_goes_when_the_window_does() {
        let base = tempfile::tempdir().unwrap();
        let mut win = window();
        let s = Scratch::in_base(base.path()).unwrap();
        let path = s.path().to_path_buf();
        s.in_use_by(win.id());
        drop(s);
        assert!(path.is_dir(), "the daemon stopped (the folder was dropped), the window is still there");
        // The next daemon's sweep: the folder is named for a daemon that is gone, the window is not.
        let old = base.path().join("kagr-4000000-0");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join(MARKER), win.id().to_string()).unwrap();
        assert_eq!(sweep_stale(base.path(), |_| false, window_alive), 0, "a folder in use is not swept");
        assert!(old.is_dir());
        // The window closes: the sweep takes both, and a drop would.
        let _ = win.kill();
        let _ = win.wait();
        assert_eq!(sweep_stale(base.path(), |_| false, window_alive), 1);
        assert!(!old.exists());
    }

    #[test]
    fn a_marker_of_a_window_that_is_gone_or_a_pid_that_is_something_else_does_not_hold_a_folder() {
        let base = tempfile::tempdir().unwrap();
        let s = Scratch::in_base(base.path()).unwrap();
        let path = s.path().to_path_buf();
        s.in_use_by(std::process::id());
        drop(s);
        assert!(!path.exists(), "this process is alive but is not a reader window");
    }
}
