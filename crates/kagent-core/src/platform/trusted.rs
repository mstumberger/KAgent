//! A program found on `PATH` that KAgent runs next to the owner's microphone or screen lock is accepted only when it is the system's:
//! its resolved path, every link and every folder on the way are owned by root and not writable by the group or by others (voice-audio.md section 4). A `PATH` that
//! starts with a folder of the user's own would otherwise put any program in front of `pw-record` or `loginctl`.

use std::collections::VecDeque;
use std::fs::Metadata;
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

/// The most links followed on the way to one program.
const HOPS_MAX: usize = 40;

/// Follow `path` to the file it leads to, one name at a time, and ask `ok` about everything passed: each folder, each link (also one in the
/// middle, and one that is a folder's), and the file. A link in a folder of the user's own could be turned to another program at any time.
fn follow(path: &Path, ok: &dyn Fn(&Path, &Metadata) -> Result<(), String>) -> Result<PathBuf, String> {
    let look = |p: &Path| std::fs::symlink_metadata(p).map_err(|e| format!("{} cannot be read: {e}", p.display())).and_then(|m| ok(p, &m).map(|_| m));
    let mut left: VecDeque<PathBuf> = VecDeque::new();
    let ahead = |p: &Path, left: &mut VecDeque<PathBuf>| p.components().rev().for_each(|c| left.push_front(PathBuf::from(c.as_os_str())));
    ahead(path, &mut left);
    let (mut at, mut hops) = (PathBuf::from("/"), 0);
    look(&at)?;
    while let Some(part) = left.pop_front() {
        if part == Path::new("..") {
            at.pop();
            continue;
        }
        if part == Path::new(".") {
            continue;
        }
        // `/` starts again at the root.
        let next = at.join(&part);
        if look(&next)?.file_type().is_symlink() {
            hops += 1;
            if hops > HOPS_MAX {
                return Err("its links lead in a circle".into());
            }
            let to = std::fs::read_link(&next).map_err(|e| format!("{} cannot be read: {e}", next.display()))?;
            ahead(&to, &mut left);
        } else {
            at = next;
        }
    }
    Ok(at)
}

/// A link must be root's (its mode says nothing); a folder or a file root's and not writable by its group or others.
fn systems(path: &Path, meta: &Metadata) -> Result<(), String> {
    let kind = if meta.is_dir() { "folder " } else { "" };
    if meta.file_type().is_symlink() {
        return if meta.uid() == 0 { Ok(()) } else { Err(format!("the link {} is not owned by root", path.display())) };
    }
    mode_ok(meta.uid(), meta.permissions().mode()).map_err(|why| format!("{kind}{}: {why}", path.display()))
}

/// `entry` as found and checked: the entry, every link on the way to its target, the target (owned by root, not writable by the group or
/// others) and EVERY folder passed. The names of the entry and the target need not match (`pw-record` is a link to `pw-cat`). Returns
/// the resolved path.
pub fn check(entry: &Path) -> Result<PathBuf, String> {
    follow(entry, &systems).map_err(|why| format!("{} is not trusted ({why}); a program must be owned by root and not writable by its group or others, and so must every folder and link on the way to it", entry.display()))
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

    /// L3 of the KB1 review: root's link to a link of the user's to a system program. The first and the last are root's; the middle one is not.
    #[test]
    fn a_link_in_the_middle_is_looked_at_too() {
        let d = tempfile::tempdir().unwrap();
        let d = std::fs::canonicalize(d.path()).unwrap();
        for folder in ["system", "user", "real"] {
            std::fs::create_dir(d.join(folder)).unwrap();
        }
        crate::testkit::write_program(d.join("real/tool"), "#!/bin/sh\n");
        let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, d.join(at)).unwrap();
        link("../user/tool", "system/direct");
        link("../user/tool", "system/tool");
        link("../real/tool", "user/tool");
        // The same through the link of a folder.
        link("../user/folder/tool", "system/through");
        link("../real", "user/folder");
        link("../real/tool", "system/good");
        link("loop", "system/loop");
        let not_the_users = |p: &Path, _: &Metadata| if p.starts_with(d.join("user")) { Err(format!("{} is the user's", p.display())) } else { Ok(()) };
        for entry in ["system/tool", "system/direct", "system/through"] {
            let why = follow(&d.join(entry), &not_the_users).unwrap_err();
            assert!(why.contains("is the user's"), "{entry}: {why}");
        }
        assert_eq!(follow(&d.join("system/good"), &not_the_users).unwrap(), d.join("real/tool"));
        assert!(follow(&d.join("system/loop"), &not_the_users).unwrap_err().contains("circle"));
        for entry in ["system/tool", "system/through", "system/good"] {
            assert_eq!(follow(&d.join(entry), &|_, _| Ok(())).unwrap(), std::fs::canonicalize(d.join(entry)).unwrap(), "the same file the system finds");
        }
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
