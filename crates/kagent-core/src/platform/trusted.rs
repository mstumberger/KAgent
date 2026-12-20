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
    /// The program as found (the entry, not the resolved target; both were checked).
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

/// The folders programs are looked up in: never `PATH`.
pub const SYSTEM_DIRS: [&str; 5] = ["/usr/bin", "/bin", "/usr/local/bin", "/usr/sbin", "/sbin"];

/// Every folder above `path` up to `/` is the system's (owned by root, not writable by group or others; a link in the chain is followed).
fn folders_ok(path: &Path) -> Result<(), String> {
    for dir in path.ancestors().skip(1) {
        let meta = std::fs::metadata(dir).map_err(|e| format!("{} cannot be read: {e}", dir.display()))?;
        mode_ok(meta.uid(), meta.permissions().mode()).map_err(|why| format!("the folder {}: {why}", dir.display()))?;
    }
    Ok(())
}

/// `entry` as found and checked: the entry (a link must be owned by root), its fully resolved target (owned by root, not writable by the
/// group or others) and EVERY folder above each of them. The names of the entry and the target need not match (`pw-record` is a link to
/// `pw-cat`). Returns the resolved path.
pub fn check(entry: &Path) -> Result<PathBuf, String> {
    let bad = |why: String| format!("{} is not trusted ({why}); a program must be owned by root and not writable by its group or others, and so must every folder above it", entry.display());
    folders_ok(entry).map_err(&bad)?;
    let own = std::fs::symlink_metadata(entry).map_err(|e| format!("{} cannot be read: {e}", entry.display()))?;
    if own.file_type().is_symlink() {
        if own.uid() != 0 {
            return Err(bad("the link is not owned by root".into()));
        }
    } else {
        mode_ok(own.uid(), own.permissions().mode()).map_err(|why| bad(why.into()))?;
    }
    let real = std::fs::canonicalize(entry).map_err(|e| format!("{} cannot be read: {e}", entry.display()))?;
    folders_ok(&real).map_err(&bad)?;
    let file = std::fs::metadata(&real).map_err(|e| format!("{} cannot be read: {e}", real.display()))?;
    mode_ok(file.uid(), file.permissions().mode()).map_err(|why| bad(format!("its target {}: {why}", real.display())))?;
    Ok(real)
}

/// The first program called `name` in `dirs`, checked: the ENTRY as found is returned (`/usr/bin/pw-record`), not its resolved target, so a
/// multi-call program (`pw-cat`) sees the name it is called by. Both the entry and the target pass `check`.
pub fn find_in(dirs: &[&Path], name: &str) -> Found {
    find_by(dirs, name, check)
}

/// `find_in` with the check given (a test's).
pub fn find_by(dirs: &[&Path], name: &str, check: impl Fn(&Path) -> Result<PathBuf, String>) -> Found {
    match dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()) {
        None => Found::Missing,
        Some(p) => match check(&p) {
            Ok(_) => Found::Trusted(p),
            Err(why) => Found::Untrusted(why),
        },
    }
}

/// The program called `name` in the system's folders (`SYSTEM_DIRS`), checked. `PATH` decides nothing.
pub fn find(name: &str) -> Found {
    let dirs: Vec<&Path> = SYSTEM_DIRS.iter().map(Path::new).collect();
    find_in(&dirs, name)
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
        // `sh` of the system: in a system folder, root-owned, in root-owned folders (when this machine is a usual one).
        if let Ok(real) = check(Path::new("/bin/sh")) {
            assert!(real.is_absolute());
            assert!(matches!(find("sh"), Found::Trusted(_)));
        }
        assert_eq!(find("kagent-no-such-program-xyz"), Found::Missing);
    }

    /// S1 of the second review: a link in the user's own folder to a system program (an interpreter) is refused, and so is a program in a
    /// folder that is not the system's; `PATH` is not consulted.
    /// S1 of the third review: what runs is the entry as found, so `pw-cat` sees `pw-record`; the entry's target is checked too.
    #[test]
    fn the_entry_is_what_is_returned_not_its_target() {
        let d = tempfile::tempdir().unwrap();
        crate::testkit::write_program(d.path().join("real"), "#!/bin/sh\nbasename \"$0\"\n");
        std::os::unix::fs::symlink("real", d.path().join("pw-record")).unwrap();
        let entry = d.path().join("pw-record");
        let seen = std::sync::Mutex::new(Vec::new());
        let found = find_by(&[d.path()], "pw-record", |p| {
            seen.lock().unwrap().push(p.to_path_buf());
            std::fs::canonicalize(p).map_err(|e| e.to_string())
        });
        assert_eq!(found, Found::Trusted(entry.clone()), "the entry, not {}", d.path().join("real").display());
        assert_eq!(seen.lock().unwrap().as_slice(), std::slice::from_ref(&entry), "the check was given the entry (it resolves the target itself)");
        // And the program that is run under that name prints that name.
        let out = std::process::Command::new(&entry).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "pw-record");
    }

    #[test]
    fn a_link_in_a_folder_of_the_user_to_a_system_program_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let link = d.path().join("loginctl");
        std::os::unix::fs::symlink("/bin/sh", &link).unwrap();
        let e = check(&link).unwrap_err();
        assert!(e.contains(&link.display().to_string()) && e.contains("is not trusted"), "{e}");
        match find_in(&[d.path()], "loginctl") {
            Found::Untrusted(why) => assert!(why.contains("is not trusted"), "{why}"),
            other => panic!("{other:?}"),
        }
        // A folder of the user's first on PATH changes nothing: the lookup is the fixed list.
        assert_eq!(find("kagent-no-such-program-xyz"), Found::Missing);
    }
}
