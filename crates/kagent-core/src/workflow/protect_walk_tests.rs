//! Unit tests of the snapshot (workflows.md section 31.3): the walk and the matcher agree, links, special files, what is not read.

use super::*;
use std::os::unix::fs::{symlink, PermissionsExt};

fn folder(files: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap().join("p");
    std::fs::create_dir_all(&root).unwrap();
    for f in files {
        std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
        std::fs::write(root.join(f), f).unwrap();
    }
    (dir, root)
}

fn list(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

fn paths(root: &Path, p: &[&str]) -> Vec<String> {
    snapshot(root, &list(p)).unwrap().entries.into_keys().collect()
}

#[test]
fn the_walk_finds_what_the_matcher_of_a_write_set_matches() {
    let files = ["a.rs", "src/a.rs", "src/x/a.rs", "src/x/y/b.md", "src/authx/a.rs", "src/auth/a.rs", "src/auth/deep/a.rs", "docs/a.md", "docs/ab.md", "Docs/a.md", ".env", "x/.env", ".git/config", ".kagent/worktrees/r/a.rs"];
    let (_d, root) = folder(&files);
    for p in ["src/auth/**", "src/*.rs", "src/**/*.rs", "**", "**/*.md", "docs/?.md", "**/.env", "src/*/a.rs", "**/x/**/b.md", "*"] {
        let want: Vec<String> = { let mut v: Vec<String> = files.iter().filter(|f| !writeset::reserved(f) && writeset::matches(p, f)).map(|f| f.to_string()).collect(); v.sort(); v };
        assert_eq!(paths(&root, &[p]), want, "{p}");
    }
    // A pattern without a wildcard: what is under it and its own name.
    assert_eq!(paths(&root, &["src/auth/"]), ["src/auth", "src/auth/a.rs", "src/auth/deep/a.rs"]);
    assert_eq!(paths(&root, &["docs/A.md"]), ["docs/A.md"], "case-sensitive: absent");
}

#[test]
fn a_change_a_new_file_a_deleted_one_and_a_mode_are_told_apart_from_nothing() {
    let (_d, root) = folder(&["keep/a", "keep/b", "gate.sh"]);
    let p = list(&["keep", "gate.sh", "later.txt"]);
    let base = snapshot(&root, &p).unwrap();
    assert_eq!((base.entries["later.txt"].as_str(), base.entries["keep"].as_str()), ("absent", "folder"));
    assert_eq!(changed(&base, &snapshot(&root, &p).unwrap()), Vec::<String>::new());
    std::fs::write(root.join("keep/a"), "other").unwrap();
    std::fs::remove_file(root.join("keep/b")).unwrap();
    std::fs::write(root.join("keep/c"), "new").unwrap();
    std::fs::write(root.join("later.txt"), "").unwrap();
    std::fs::set_permissions(root.join("gate.sh"), std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    assert_eq!(changed(&base, &snapshot(&root, &p).unwrap()), ["gate.sh", "keep/a", "keep/b", "keep/c", "later.txt"]);
    std::fs::remove_dir_all(root.join("keep")).unwrap();
    assert!(changed(&base, &snapshot(&root, &p).unwrap()).contains(&"keep".to_string()), "the folder itself is gone");
}

#[test]
fn a_fifo_a_dangling_link_and_a_loop_do_not_block() {
    let (dir, root) = folder(&["keep/a"]);
    let fifo = std::process::Command::new("mkfifo").arg(root.join("keep/pipe")).status().unwrap();
    assert!(fifo.success());
    symlink("nowhere", root.join("keep/dangling")).unwrap();
    symlink("loop", root.join("keep/loop")).unwrap();
    symlink("..", root.join("keep/up")).unwrap();
    symlink(dir.path(), root.join("keep/out")).unwrap();
    std::fs::write(dir.path().join("outside"), "x").unwrap();
    let s = snapshot(&root, &list(&["keep"])).unwrap();
    assert!(s.entries["keep/pipe"].starts_with("fifo:"));
    for l in ["keep/dangling", "keep/loop", "keep/out"] {
        assert!(s.entries[l].starts_with("link:"), "{l}");
    }
    assert!(!s.entries.keys().any(|k| k.contains("outside")), "a link is not followed out of the folder");
    // The link's text is what is kept: another target is a change.
    std::fs::remove_file(root.join("keep/dangling")).unwrap();
    symlink("elsewhere", root.join("keep/dangling")).unwrap();
    assert_eq!(changed(&s, &snapshot(&root, &list(&["keep"])).unwrap()), ["keep/dangling"]);
}

#[test]
fn a_change_behind_a_link_is_a_change_of_the_protected_path() {
    let (_d, root) = folder(&["real/gate.sh", "conf/env", "src/a"]);
    symlink("real", root.join("scripts")).unwrap();
    symlink("conf/env", root.join(".env")).unwrap();
    symlink(".", root.join("self")).unwrap();
    for (p, target) in [("scripts/gate.sh", "real/gate.sh"), ("scripts/*.sh", "real/gate.sh"), ("scripts", "real/gate.sh"), (".env", "conf/env"), ("self/src/a", "src/a")] {
        let base = snapshot(&root, &list(&[p])).unwrap();
        let was = std::fs::read(root.join(target)).unwrap();
        std::fs::write(root.join(target), "changed").unwrap();
        assert!(!changed(&base, &snapshot(&root, &list(&[p])).unwrap()).is_empty(), "{p}");
        std::fs::write(root.join(target), was).unwrap();
        assert!(changed(&base, &snapshot(&root, &list(&[p])).unwrap()).is_empty(), "{p}: undone");
    }
}

#[test]
fn a_folder_swapped_for_a_link_is_a_change() {
    let (_d, root) = folder(&["scripts/gate.sh", "mine/gate.sh"]);
    for p in ["scripts/gate.sh", "scripts/*.sh"] {
        let base = snapshot(&root, &list(&[p])).unwrap();
        std::fs::rename(root.join("scripts"), root.join("old")).unwrap();
        symlink("mine", root.join("scripts")).unwrap();
        assert!(changed(&base, &snapshot(&root, &list(&[p])).unwrap()).contains(&"scripts".to_string()), "{p}");
        std::fs::remove_file(root.join("scripts")).unwrap();
        std::fs::rename(root.join("old"), root.join("scripts")).unwrap();
    }
}

#[test]
fn what_cannot_be_read_or_is_too_much_is_an_error() {
    let (_d, root) = folder(&["keep/a", "keep/shut/b"]);
    if !kagent_is_root() {
        std::fs::set_permissions(root.join("keep/a"), std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(snapshot(&root, &list(&["keep"])).unwrap_err().contains("keep/a cannot be read"));
        std::fs::set_permissions(root.join("keep/a"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(root.join("keep/shut"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let shut = snapshot(&root, &list(&["keep"]));
        std::fs::set_permissions(root.join("keep/shut"), std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
        assert!(shut.unwrap_err().contains("keep/shut cannot be read"));
    }
    assert!(snapshot(&root.join("gone"), &list(&["keep"])).is_err());
    std::fs::create_dir(root.join("many")).unwrap();
    for i in 0..=MAX_FILES {
        std::fs::write(root.join(format!("many/{i}")), "").unwrap();
    }
    assert!(snapshot(&root, &list(&["many"])).unwrap_err().contains("more than 5000 files"));
    assert!(snapshot(&root, &list(&["keep"])).is_ok());
}

fn kagent_is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

#[test]
fn files_over_the_byte_cap_are_an_error_and_never_left_out() {
    // Sparse files: they have a size and use no disk.
    let (_d, root) = folder(&["keep/small"]);
    let big = File::create(root.join("keep/big")).unwrap();
    big.set_len(MAX_BYTES + 1).unwrap();
    assert_eq!(snapshot(&root, &list(&["keep"])).unwrap_err(), TOO_LARGE);
    // The cap is for all files together: this one alone is under it, with what was read before it is not.
    big.set_len(MAX_BYTES - 1).unwrap();
    std::fs::rename(root.join("keep/small"), root.join("keep/a")).unwrap();
    assert_eq!(snapshot(&root, &list(&["keep"])).unwrap_err(), TOO_LARGE);
    std::fs::remove_file(root.join("keep/big")).unwrap();
    assert!(snapshot(&root, &list(&["keep"])).is_ok());
}

#[test]
fn an_added_pattern_brings_its_own_base_and_hides_no_violation() {
    let (_d, root) = folder(&["keep/a", "new/b"]);
    let old = list(&["keep/**"]);
    let mut base = snapshot(&root, &old).unwrap();
    // During the round: a file under the old pattern and a change under the new one, both before the owner adds it.
    std::fs::write(root.join("keep/planted"), "x").unwrap();
    std::fs::write(root.join("new/b"), "changed before").unwrap();
    let added = list(&["keep/planted", "new"]);
    let now = snapshot(&root, &old).unwrap();
    grow(&mut base, &old, &now, snapshot(&root, &added).unwrap());
    let all: Vec<String> = [old, added].concat();
    assert_eq!(changed(&base, &snapshot(&root, &all).unwrap()), ["keep/planted"], "still a violation; the earlier change of new/b is not");
    std::fs::write(root.join("new/b"), "changed after").unwrap();
    assert_eq!(changed(&base, &snapshot(&root, &all).unwrap()), ["keep/planted", "new/b"]);
}

#[test]
fn the_binds_are_the_protected_paths_that_exist_and_a_folder_is_one() {
    let (dir, root) = folder(&["keep/a", "keep/deep/b", "gate.sh", "src/a.rs", "src/x/b.rs", "src/c.md", "real/z"]);
    symlink("real", root.join("via")).unwrap();
    symlink("src/c.md", root.join("doc")).unwrap();
    symlink(dir.path(), root.join("out")).unwrap();
    let of = |p: &[&str]| -> Vec<String> { binds(&root, &list(p)).unwrap().iter().map(|b| b.strip_prefix(&root).unwrap().to_string_lossy().to_string()).collect() };
    assert_eq!(of(&["keep/", "gate.sh", "src/**/*.rs", "later"]), ["gate.sh", "keep", "src/a.rs", "src/x/b.rs"]);
    assert_eq!(of(&["via/z", "doc", "out"]), ["real/z", "src/c.md"], "a link is bound by what it leads to, and only inside the folder");
    assert_eq!(of(&[]), Vec::<String>::new());
    assert!(binds(&root.join("gone"), &list(&["keep"])).is_err());
    for i in 0..=MAX_BINDS {
        std::fs::write(root.join(format!("real/{i}.txt")), "").unwrap();
    }
    assert!(binds(&root, &list(&["real/*.txt"])).unwrap_err().contains("more than 500 read-only binds"));
    assert_eq!(of(&["real"]), ["real"]);
}

#[test]
fn a_link_that_leads_to_something_protected_is_kept_by_where_it_points() {
    let (dir, root) = folder(&["a/gate.sh", "b/gate.sh", "c/none.txt"]);
    std::fs::create_dir_all(dir.path().join("away/deep")).unwrap();
    std::fs::write(dir.path().join("away/gate.sh"), "away").unwrap();
    let point = |name: &str, to: &str| {
        let _ = std::fs::remove_file(root.join(name));
        symlink(to, root.join(name)).unwrap();
    };
    point("current", "a");
    point("out", "../away");
    // Not a way to anything protected: a link to a file, to a folder without one, and one that leads nowhere.
    point("tool", "a/gate.sh");
    point("plain", "c");
    point("nowhere", "gone");
    let p = list(&["**/gate.sh"]);
    let base = snapshot(&root, &p).unwrap();
    assert_eq!(base.entries.keys().map(String::as_str).collect::<Vec<_>>(), ["a/gate.sh", "b/gate.sh", "current", "out"]);
    let now = || changed(&base, &snapshot(&root, &p).unwrap());
    // Both folders are covered, and not one file changed: the protected name `current/gate.sh` is another file now.
    point("current", "b");
    assert_eq!(now(), ["current"]);
    point("current", "a");
    point("out", "../away/deep");
    assert_eq!(now(), ["out"]);
    point("out", "../away");
    point("plain", "b");
    point("more", "../away");
    assert_eq!(now(), ["more", "plain"], "a new way to a protected name");
    point("plain", "c");
    std::fs::remove_file(root.join("more")).unwrap();
    assert!(now().is_empty());
}

#[test]
fn a_link_made_during_the_round_is_not_excused_by_an_added_pattern() {
    let (_d, root) = folder(&["a/gate.sh", "b/gate.sh"]);
    let old = list(&["**/gate.sh"]);
    let mut base = snapshot(&root, &old).unwrap();
    symlink("a", root.join("sneaky")).unwrap();
    let added = list(&["*/gate.sh"]);
    let now = snapshot(&root, &old).unwrap();
    grow(&mut base, &old, &now, snapshot(&root, &added).unwrap());
    let all: Vec<String> = [old, added].concat();
    assert!(changed(&base, &snapshot(&root, &all).unwrap()).contains(&"sneaky".to_string()));
}
