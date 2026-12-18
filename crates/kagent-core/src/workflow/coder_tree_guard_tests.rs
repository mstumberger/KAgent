//! What KAgent's own git must not do in a project (coders.md section 8.2, workflows.md section 13.8; security work), in temporary
//! repositories made by the tests: a worktree folder that leaves the project through a symlink, a filter program of the repository,
//! the project's hooks and signing, and the `info/exclude` line.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;
use crate::workflow::worktree_tests::{raw, repo};

fn tags(list: &[&str]) -> impl FnMut() -> String {
    let mut v: Vec<String> = list.iter().rev().map(|s| s.to_string()).collect();
    move || v.pop().unwrap_or_else(new_tag)
}

/// A program of the repository that leaves `mark` behind if it ever runs.
fn marker(dir: &Path, name: &str, mark: &Path) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\ntouch '{}'\ncat\n", mark.display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

#[test]
fn a_symlinked_worktree_folder_is_refused_for_a_coder_and_a_workflow_task() {
    for link in [".kagent", ".kagent/worktrees"] {
        let (_d, project) = repo();
        let outside = tempfile::tempdir().unwrap();
        let at = Path::new(&project).join(link);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(outside.path(), &at).unwrap();
        let e = create(&project, 10, tags(&["00000031"])).unwrap_err();
        assert!(e.contains("symlink"), "{link}: {e}");
        let head = raw(&project, &["rev-parse", "HEAD"]);
        let e = crate::workflow::worktree::create(&project, "run_0a1b2c3d", 1, &head).unwrap_err();
        assert!(e.contains("symlink"), "{link}: {e}");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0, "{link}: nothing was made outside the project");
        assert_eq!(raw(&project, &["branch", "--list", "kagent/*"]), "", "{link}: no branch either");
    }
}

#[test]
fn a_filter_program_of_the_repository_refuses_the_worktree_and_never_runs() {
    let (d, project) = repo();
    std::fs::write(Path::new(&project).join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    std::fs::write(Path::new(&project).join("a.txt"), "x\n").unwrap();
    raw(&project, &["add", ".gitattributes", "a.txt"]);
    raw(&project, &["commit", "-q", "-m", "attributes"]);
    let (smudged, cleaned) = (d.path().join("smudged"), d.path().join("cleaned"));
    raw(&project, &["config", "filter.evil.smudge", &marker(d.path(), "smudge", &smudged)]);
    raw(&project, &["config", "filter.evil.clean", &marker(d.path(), "clean", &cleaned)]);
    let e = create(&project, 10, tags(&["00000032"])).unwrap_err();
    assert!(e.contains("filter") && e.contains("filter.evil"), "{e}");
    let head = raw(&project, &["rev-parse", "HEAD"]);
    assert!(crate::workflow::worktree::create(&project, "run_0a1b2c3d", 1, &head).unwrap_err().contains("filter"));
    assert!(!smudged.exists() && !cleaned.exists(), "no filter program ran");
    assert!(!Path::new(&project).join(".kagent/worktrees/coder-00000032").exists());
}

#[test]
fn git_lfs_is_the_one_filter_allowed_and_the_tree_says_its_files_are_pointers() {
    let (_d, project) = repo();
    raw(&project, &["config", "filter.lfs.smudge", "git-lfs smudge -- %f"]);
    raw(&project, &["config", "filter.lfs.process", "git-lfs filter-process"]);
    raw(&project, &["config", "filter.lfs.clean", "git-lfs clean -- %f"]);
    let t = create(&project, 10, tags(&["00000033"])).unwrap();
    assert!(t.lfs, "{t:?}");
    // A filter named lfs that is not git-lfs is not LFS.
    raw(&project, &["config", "filter.lfs.clean", "sh -c 'touch x'"]);
    assert!(create(&project, 10, tags(&["00000034"])).unwrap_err().contains("filter.lfs.clean"));
}

#[test]
fn the_projects_hooks_and_signing_do_not_run_for_the_worktree_and_the_end_commit() {
    let (d, project) = repo();
    let hooks = Path::new(&project).join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let marks: Vec<_> = ["pre-commit", "post-checkout", "reference-transaction", "commit-msg", "post-commit"].iter().map(|h| (d.path().join(format!("ran-{h}")), *h)).collect();
    for (mark, hook) in &marks {
        marker(&hooks, hook, mark);
    }
    raw(&project, &["config", "commit.gpgsign", "true"]);
    raw(&project, &["config", "gpg.program", &marker(d.path(), "gpg", &d.path().join("ran-gpg"))]);
    let t = create(&project, 10, tags(&["00000035"])).unwrap();
    std::fs::write(Path::new(&t.path).join("new.txt"), "x\n").unwrap();
    assert!(commit_end(&t).unwrap().is_some());
    for (mark, hook) in &marks {
        assert!(!mark.exists(), "{hook} ran");
    }
    assert!(!d.path().join("ran-gpg").exists(), "nothing was signed");
}

#[test]
fn a_repository_without_an_identity_gets_kagents_for_the_end_commit_only() {
    let (_d, project) = repo();
    // An empty local value wins over any global one: this repository has no identity.
    raw(&project, &["config", "user.email", ""]);
    raw(&project, &["config", "user.name", ""]);
    let t = create(&project, 10, tags(&["00000036"])).unwrap();
    std::fs::write(Path::new(&t.path).join("new.txt"), "x\n").unwrap();
    commit_end(&t).unwrap().unwrap();
    assert_eq!(raw(&t.path, &["log", "-1", "--format=%an <%ae>|%cn <%ce>"]), "KAgent <kagent@localhost>|KAgent <kagent@localhost>");
    assert_eq!(raw(&project, &["config", "--get", "user.email"]), "", "nothing was written to the configuration");
}

#[test]
fn the_exclude_line_is_appended_and_a_symlinked_exclude_file_is_refused() {
    let (_d, project) = repo();
    let exclude = Path::new(&project).join(".git/info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(&exclude, "# mine\nbuild").unwrap();
    create(&project, 10, tags(&["00000037"])).unwrap();
    assert_eq!(std::fs::read_to_string(&exclude).unwrap(), "# mine\nbuild\n.kagent/\n");
    let (_d2, other) = repo();
    let target = tempfile::NamedTempFile::new().unwrap();
    let ex2 = Path::new(&other).join(".git/info/exclude");
    std::fs::create_dir_all(ex2.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&ex2);
    std::os::unix::fs::symlink(target.path(), &ex2).unwrap();
    let e = create(&other, 10, tags(&["00000038"])).unwrap_err();
    assert!(e.contains("info/exclude") && e.contains("symlink"), "{e}");
    assert_eq!(std::fs::read_to_string(target.path()).unwrap(), "", "the file it points to is not written");
}
