//! Unit tests of the comparison of commits (workflows.md section 31.3), in temporary repositories.

use std::path::{Path, PathBuf};

use super::super::conflict_tests::git;
use super::super::protect_walk::snapshot;
use super::*;

fn repo() -> (tempfile::TempDir, PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q", "-b", "work"]);
    for (f, t) in [("gate.sh", "exit 1\n"), ("free.txt", "free\n")] {
        std::fs::write(root.join(f), t).unwrap();
    }
    std::os::unix::fs::symlink("gate.sh", root.join("link")).unwrap();
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "-q", "-m", "first"]);
    let from = git(&root, &["rev-parse", "HEAD"]);
    (dir, root, from)
}

fn commit(root: &Path) {
    git(root, &["add", "--all"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "work"]);
}

fn list(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_committed_change_is_found_though_the_folder_and_the_index_hide_it() {
    let (_d, root, from) = repo();
    let patterns = list(&["gate.sh", "link", "later"]);
    let base = snapshot(&root, &patterns).unwrap();
    let look = || changed_in_commits(&root.to_string_lossy(), &from, "work", &patterns, &base).unwrap().into_keys().collect::<Vec<_>>();
    assert!(look().is_empty());
    std::fs::write(root.join("free.txt"), "changed\n").unwrap();
    commit(&root);
    assert!(look().is_empty(), "a path nobody protects");
    // Staged, put back in the folder, and hidden from `status` and `add`.
    std::fs::write(root.join("gate.sh"), "exit 0\n").unwrap();
    git(&root, &["add", "gate.sh"]);
    std::fs::write(root.join("gate.sh"), "exit 1\n").unwrap();
    git(&root, &["update-index", "--skip-worktree", "gate.sh"]);
    commit(&root);
    assert_eq!(snapshot(&root, &patterns).unwrap(), base, "the folder shows nothing");
    assert_eq!(look(), ["gate.sh"]);
    // The branch is what is merged: another HEAD does not hide it, and a `git replace` of the commit neither.
    let bad = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["update-ref", "--no-deref", "HEAD", &from]);
    assert_eq!(look(), ["gate.sh"], "the branch still holds it");
    git(&root, &["replace", &bad, &from]);
    assert_eq!(look(), ["gate.sh"]);
}

#[test]
fn a_new_a_deleted_and_a_retargeted_path_are_changes_and_the_bases_own_content_is_not() {
    let (_d, root, from) = repo();
    // The worker changed two of them before the owner protected them: the base is what was there then.
    std::fs::write(root.join("gate.sh"), "exit 2\n").unwrap();
    std::fs::write(root.join("made"), "made\n").unwrap();
    std::fs::remove_file(root.join("free.txt")).unwrap();
    let patterns = list(&["*"]);
    let base = snapshot(&root, &patterns).unwrap();
    commit(&root);
    let look = || changed_in_commits(&root.to_string_lossy(), &from, "work", &patterns, &base).unwrap().into_keys().collect::<Vec<_>>();
    assert!(look().is_empty(), "{:?}", look());
    std::fs::write(root.join("made"), "other\n").unwrap();
    std::fs::write(root.join("new"), "new\n").unwrap();
    std::fs::write(root.join("free.txt"), "back\n").unwrap();
    std::fs::remove_file(root.join("link")).unwrap();
    std::os::unix::fs::symlink("made", root.join("link")).unwrap();
    std::fs::remove_file(root.join("gate.sh")).unwrap();
    commit(&root);
    assert_eq!(look(), ["free.txt", "gate.sh", "link", "made", "new"]);
}

#[test]
fn what_cannot_be_compared_is_an_error() {
    let (_d, root, from) = repo();
    let base = Snapshot::default();
    let dir = root.to_string_lossy().to_string();
    assert!(changed_in_commits(&dir, &from, "gone", &list(&["*"]), &base).is_err());
    assert!(rows(":100644 100644 a b M").is_err());
}
