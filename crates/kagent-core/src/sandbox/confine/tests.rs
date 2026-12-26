use super::*;

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
    home: PathBuf,
}

/// A task folder, a folder outside it with a file the worker must never change, and a fake home with a secret.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let (root, outside, home) = (base.join("wt"), base.join("outside"), base.join("home"));
    for d in [&root, &outside, &home.join(".ssh")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(outside.join("keep.txt"), "the owner's\n").unwrap();
    std::fs::write(home.join(".ssh/id_ed25519"), "SECRET\n").unwrap();
    Rig { _dir: dir, root, outside, home }
}

fn forbidden(r: &Rig) -> Forbidden {
    Forbidden::new(&r.home, &[])
}

#[test]
fn a_path_is_taken_apart_before_anything_is_opened() {
    let r = rig();
    assert_eq!(relative(&r.root, "src/a.rs", &r.home).unwrap(), PathBuf::from("src/a.rs"));
    assert_eq!(relative(&r.root, &r.root.join("./src/a.rs").to_string_lossy(), &r.home).unwrap(), PathBuf::from("src/a.rs"));
    for (typed, why) in [("src/../../outside/keep.txt", "`..`"), ("../outside/keep.txt", "`..`"), ("/etc/passwd", "outside the task's folder"), ("~/.bashrc", "outside the task's folder"), (".git/hooks/pre-commit", "under .git"), (".git", "under .git"), (".kagent/x", "under .kagent"), (".", "the task's folder itself")] {
        let err = relative(&r.root, typed, &r.home).unwrap_err();
        assert!(err.contains(why), "{typed}: {err}");
    }
}

#[test]
fn a_write_lands_inside_and_a_new_file_is_created() {
    let r = rig();
    write_in(&r.root, Path::new("src/a.rs"), "fn main() {}\n", true).unwrap();
    assert_eq!(std::fs::read_to_string(r.root.join("src/a.rs")).unwrap(), "fn main() {}\n");
    assert!(write_in(&r.root, Path::new("src/a.rs"), "x", true).unwrap_err().contains("already exists"));
    write_in(&r.root, Path::new("src/a.rs"), "short\n", false).unwrap();
    assert_eq!(read_in(&r.root, Path::new("src/a.rs")).unwrap().as_deref(), Some("short\n"), "overwritten, not appended to the old bytes");
    assert_eq!(read_in(&r.root, Path::new("src/none.rs")).unwrap(), None);
    assert!(write_in(&r.root, Path::new("nofolder/a.rs"), "x", false).unwrap_err().contains("does not exist"));
}

#[test]
fn a_symlink_anywhere_in_the_path_is_refused() {
    let r = rig();
    std::os::unix::fs::symlink(&r.outside, r.root.join("link")).unwrap();
    std::os::unix::fs::symlink(r.outside.join("keep.txt"), r.root.join("src/keep.txt")).unwrap();
    let err = write_in(&r.root, Path::new("link/keep.txt"), "pwned", false).unwrap_err();
    assert!(err.contains("symlink"), "{err}");
    let err = write_in(&r.root, Path::new("link/new.txt"), "pwned", false).unwrap_err();
    assert!(err.contains("symlink"), "{err}");
    let err = write_in(&r.root, Path::new("src/keep.txt"), "pwned", false).unwrap_err();
    assert!(err.contains("symlink"), "{err}");
    assert!(read_in(&r.root, Path::new("src/keep.txt")).unwrap_err().contains("symlink"));
    assert_eq!(std::fs::read_to_string(r.outside.join("keep.txt")).unwrap(), "the owner's\n");
    assert!(!r.outside.join("new.txt").exists());
}

#[test]
fn a_hard_link_to_a_file_outside_is_refused() {
    let r = rig();
    std::fs::hard_link(r.outside.join("keep.txt"), r.root.join("src/linked.txt")).unwrap();
    let err = write_in(&r.root, Path::new("src/linked.txt"), "pwned", false).unwrap_err();
    assert!(err.contains("hard links"), "{err}");
    assert_eq!(std::fs::read_to_string(r.outside.join("keep.txt")).unwrap(), "the owner's\n", "not even truncated");
}

#[test]
fn a_folder_swapped_after_the_check_leads_nowhere() {
    let r = rig();
    // The folder is opened (checked) first; then it is moved away and a symlink to the outside put in its place.
    let (dir, name) = parent_of(&r.root, Path::new("src/a.rs")).unwrap();
    std::fs::rename(r.root.join("src"), r.root.join("src.old")).unwrap();
    std::os::unix::fs::symlink(&r.outside, r.root.join("src")).unwrap();
    write_at(&dir, &name, &r.root.join("src/a.rs"), "work\n", false, None).unwrap();
    assert_eq!(std::fs::read_to_string(r.root.join("src.old/a.rs")).unwrap(), "work\n", "the write went into the folder that was checked");
    assert!(!r.outside.join("a.rs").exists(), "nothing lands outside");
    // A later write by the swapped name is refused: the path now goes through a symlink.
    assert!(write_in(&r.root, Path::new("src/a.rs"), "x", false).unwrap_err().contains("symlink"));
}

#[test]
fn a_read_is_checked_by_what_was_opened() {
    let r = rig();
    let f = forbidden(&r);
    std::os::unix::fs::symlink(r.home.join(".ssh/id_ed25519"), r.root.join("innocent.txt")).unwrap();
    let err = open_read(&r.root.join("innocent.txt"), &f, false).unwrap_err();
    assert!(err.contains("never reads") && err.contains(".ssh"), "{err}");
    assert!(open_read(&r.home.join(".ssh/id_ed25519"), &f, false).is_err());
    assert!(open_read(&r.home.join(".ssh"), &f, false).is_err(), "nor its folder");
    let (_, real) = open_read(&r.outside.join("keep.txt"), &f, false).unwrap();
    assert_eq!(real, r.outside.join("keep.txt"), "other reads are as before");
    assert!(open_read(&r.home, &f, false).is_ok(), "the home folder can be listed");
    assert!(open_read(&r.home, &f, true).is_err(), "but not searched: it holds the deny list");
}

/// A worker's judged write (agents.md section 2b): a regular file moved onto the judged name, a file put where none was judged, and
/// a file moved onto the name right before the cut are not written.
#[test]
fn a_judged_worker_write_refuses_any_other_file() {
    use crate::tools::change::judged::{hook, Judged, CHANGED};
    let r = rig();
    let a = r.root.join("src/a.rs");
    std::fs::write(&a, "judged\n").unwrap();
    let id = |p: &Path| std::fs::metadata(p).map(|m| crate::tools::change::judged::id_of_meta(&m)).ok();
    let judged = Judged { path: a.clone(), id: id(&a), text: None };
    // Moved onto the name after the judgment.
    std::fs::write(r.root.join("src/b.rs"), "the owner's b\n").unwrap();
    std::fs::rename(r.root.join("src/b.rs"), &a).unwrap();
    assert_eq!(write_in_judged(&r.root, Path::new("src/a.rs"), "x", false, Some(&judged)).unwrap_err(), CHANGED);
    assert_eq!(read_in_judged(&r.root, Path::new("src/a.rs"), Some(&judged)).unwrap_err(), CHANGED);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "the owner's b\n");
    // Judged absent, a file there now.
    let none = Judged { path: r.root.join("src/new.rs"), id: None, text: None };
    std::fs::write(r.root.join("src/new.rs"), "came meanwhile\n").unwrap();
    assert_eq!(write_in_judged(&r.root, Path::new("src/new.rs"), "x", false, Some(&none)).unwrap_err(), CHANGED);
    assert_eq!(std::fs::read_to_string(r.root.join("src/new.rs")).unwrap(), "came meanwhile\n");
    // Moved onto the name between the open and the cut.
    let judged = Judged { path: a.clone(), id: id(&a), text: None };
    std::fs::write(r.root.join("src/c.rs"), "the owner's c\n").unwrap();
    let (a2, c2) = (a.clone(), r.root.join("src/c.rs"));
    hook::before_cut(&a, move || std::fs::rename(&c2, &a2).unwrap());
    assert_eq!(write_in_judged(&r.root, Path::new("src/a.rs"), "x", false, Some(&judged)).unwrap_err(), CHANGED);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "the owner's c\n");
    // The judged file itself is written.
    let judged = Judged { path: a.clone(), id: id(&a), text: None };
    write_in_judged(&r.root, Path::new("src/a.rs"), "work\n", false, Some(&judged)).unwrap();
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "work\n");
}

/// A file moved onto the name during a worker's write: the error is `MOVED`, never success (agents.md section 2b).
#[test]
fn a_worker_write_whose_name_moved_during_the_write_says_so() {
    use crate::tools::change::judged::{hook, MOVED};
    let r = rig();
    let a = r.root.join("src/a.rs");
    std::fs::write(&a, "old\n").unwrap();
    std::fs::write(r.root.join("src/b.rs"), "the owner's b\n").unwrap();
    let (a2, b2) = (a.clone(), r.root.join("src/b.rs"));
    hook::after_write(&a, move || std::fs::rename(&b2, &a2).unwrap());
    assert_eq!(write_in_judged(&r.root, Path::new("src/a.rs"), "work\n", false, None).unwrap_err(), MOVED);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "the owner's b\n");
}

/// A judged file removed before the open: refused as changed, and no empty file is left behind (S3 of the security review).
#[test]
fn a_judged_file_that_is_gone_is_not_created_empty() {
    use crate::tools::change::judged::{Judged, CHANGED};
    let r = rig();
    let a = r.root.join("src/a.rs");
    std::fs::write(&a, "judged\n").unwrap();
    let id = std::fs::metadata(&a).map(|m| crate::tools::change::judged::id_of_meta(&m)).ok();
    let judged = Judged { path: a.clone(), id, text: None };
    std::fs::remove_file(&a).unwrap();
    assert_eq!(write_in_judged(&r.root, Path::new("src/a.rs"), "x", false, Some(&judged)).unwrap_err(), CHANGED);
    assert!(!a.exists(), "no empty file");
}
