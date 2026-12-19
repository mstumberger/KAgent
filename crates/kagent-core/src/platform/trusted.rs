//! A program found on `PATH` that KAgent runs next to the owner's microphone or screen lock is accepted only when it is the system's:
//! its resolved path and its folder are owned by root and not writable by the group or by others (voice-audio.md section 4). A `PATH` that
//! starts with a folder of the user's own would otherwise put any program in front of `pw-record` or `loginctl`.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What a search for a program found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No such program on `PATH`.
    Missing,
    /// There is one and it is not the system's: the sentence names the path and says why.
    Untrusted(String),
    /// The resolved path of the program.
    Trusted(PathBuf),
}

/// Whether a file or folder of owner `uid` and `mode` is the system's (pure).
pub fn mode_ok(uid: u32, mode: u32) -> Result<(), &'static str> {
    if uid != 0 {
        Err("it is not owned by root")
    } else if mode & 0o022 != 0 {
        Err("it can be written by its group or by others")
    } else {
        Ok(())
    }
}

/// `path` resolved (symlinks followed) and checked, with its folder.
pub fn check(path: &Path) -> Result<PathBuf, String> {
    let real = std::fs::canonicalize(path).map_err(|e| format!("{} cannot be read: {e}", path.display()))?;
    let bad = |what: &Path, why: &str| format!("{} is not trusted ({}: {why}); a program must be owned by root and not writable by its group or others, and so must its folder", real.display(), what.display());
    let file = std::fs::metadata(&real).map_err(|e| format!("{} cannot be read: {e}", real.display()))?;
    mode_ok(file.uid(), file.permissions().mode()).map_err(|why| bad(&real, why))?;
    let dir = real.parent().ok_or_else(|| bad(&real, "it has no folder"))?;
    let meta = std::fs::metadata(dir).map_err(|e| format!("{} cannot be read: {e}", dir.display()))?;
    mode_ok(meta.uid(), meta.permissions().mode()).map_err(|why| bad(dir, why))?;
    Ok(real)
}

/// The first program called `name` on `PATH`, checked.
pub fn find(name: &str) -> Found {
    let Some(path) = std::env::var_os("PATH") else { return Found::Missing };
    match std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()) {
        None => Found::Missing,
        Some(p) => match check(&p) {
            Ok(real) => Found::Trusted(real),
            Err(why) => Found::Untrusted(why),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_root_owned_file_nobody_else_writes_is_the_systems() {
        assert!(mode_ok(0, 0o755).is_ok());
        assert!(mode_ok(0, 0o555).is_ok());
        assert!(mode_ok(1000, 0o755).is_err(), "the user's own");
        assert!(mode_ok(0, 0o775).is_err(), "group writable");
        assert!(mode_ok(0, 0o757).is_err(), "world writable");
        assert!(mode_ok(0, 0o777).is_err());
    }

    #[test]
    fn a_program_of_the_user_is_refused_with_its_path_and_a_system_one_is_not() {
        let d = tempfile::tempdir().unwrap();
        let mine = d.path().join("pw-record");
        crate::testkit::write_program(&mine, "#!/bin/sh\n");
        let e = check(&mine).unwrap_err();
        assert!(e.contains(&mine.display().to_string()) && e.contains("is not trusted"), "{e}");
        // `sh` of the system: found on PATH, root-owned, in a root-owned folder (when this machine is a usual one).
        if let Ok(real) = check(Path::new("/bin/sh")) {
            assert!(real.is_absolute());
        }
        assert_eq!(find("kagent-no-such-program-xyz"), Found::Missing);
    }
}
