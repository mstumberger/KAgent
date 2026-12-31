//! The processes of the window's browser, found by its profile (footprint.md section 8.1, "The browser behind its launcher").
//! The daemon's child is not always the browser: `/usr/bin/brave-browser` and `google-chrome` are shell scripts that start the
//! browser as THEIR child and wait for it, and a Chromium of today moves itself into a scope of its own. A signal to the child
//! then ends the script and leaves the window on the screen, with nothing left to close it. The browser is found by what only
//! KAgent's window has: `--user-data-dir=<data>/app-profile`. Read from `/proc`, no program is started.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Of `procs` (process id and arguments) the ones that are this profile's browser or its launcher: the profile is an argument of
/// its own and the process is not one of the browser's helpers (`--type=renderer`, `--type=gpu-process`...), which end with it
/// (pure, tested).
pub fn main_pids(procs: impl IntoIterator<Item = (u32, Vec<String>)>, profile: &Path) -> Vec<u32> {
    let want = format!("--user-data-dir={}", profile.display());
    procs.into_iter().filter(|(_, argv)| argv.contains(&want) && !argv.iter().any(|a| a.starts_with("--type="))).map(|(pid, _)| pid).collect()
}

/// The running ones, of this user only.
pub fn running(profile: &Path) -> Vec<u32> {
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let procs = dir.flatten().filter_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        if e.metadata().ok().map(|m| m.uid()) != me {
            return None;
        }
        let raw = std::fs::read(e.path().join("cmdline")).ok()?;
        Some((pid, raw.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect()))
    });
    main_pids(procs, profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_browser_and_its_launcher_are_found_by_the_profile_and_nothing_else_is() {
        let profile = Path::new("/home/o/.local/share/kagent/app-profile");
        let dir = "--user-data-dir=/home/o/.local/share/kagent/app-profile";
        let procs = vec![
            (10, argv(&["/bin/bash", "/usr/bin/brave-browser", "--app=http://127.0.0.1:7878/?app", "--class=kagent-app", dir])),
            (11, argv(&["/opt/brave.com/brave/brave", "--app=http://127.0.0.1:7878/?app", "--class=kagent-app", dir])),
            (12, argv(&["/opt/brave.com/brave/brave", "--type=renderer", dir])),
            (13, argv(&["/opt/brave.com/brave/brave", "--type=zygote", dir])),
            (14, argv(&["/opt/brave.com/brave/brave", "--user-data-dir=/home/o/.config/BraveSoftware/Brave-Browser"])),
            (15, argv(&["/opt/brave.com/brave/brave"])),
            (16, argv(&["/opt/brave.com/brave/brave", "--user-data-dir=/home/o/.local/share/kagent/app-profile-other"])),
            (17, argv(&["/opt/brave.com/brave/brave", "--headless=new", "--user-data-dir=/home/o/.local/share/kagent/reader-profile"])),
            (18, argv(&["grep", "user-data-dir=/home/o/.local/share/kagent/app-profile"])),
        ];
        assert_eq!(main_pids(procs, profile), [10, 11], "the launcher and the browser; no helper, no browser of the owner, no other profile");
    }

    #[test]
    fn no_process_of_this_test_run_has_a_profile_nobody_started() {
        let d = tempfile::tempdir().unwrap();
        assert!(running(&d.path().join("app-profile")).is_empty());
    }
}
