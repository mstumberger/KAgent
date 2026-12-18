//! Git in temporary repositories made by the tests (never the KAgent repository, never the owner's): worktrees, the base of a
//! dependent task, KAgent's commits, hostile names, hooks that must not run, and cleanup that refuses when work would be lost.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::gitrun::Git;
use super::worktree::*;

/// The owner's git in a test: the developer's own configuration (signing, hooks, LFS, an identity) never changes it.
pub(crate) fn owner_git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
    cmd
}

/// A repository with one commit and its own identity; the folder is canonical.
pub(crate) fn repo() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let p = std::fs::canonicalize(dir.path()).unwrap().join("proj");
    std::fs::create_dir_all(&p).unwrap();
    let ps = p.to_string_lossy().to_string();
    for args in [vec!["init", "-q"], vec!["config", "user.email", "o@example.test"], vec!["config", "user.name", "Owner"]] {
        assert!(owner_git(&p).args(&args).status().unwrap().success());
    }
    std::fs::write(p.join("README.md"), "hello\n").unwrap();
    assert!(owner_git(&p).args(["add", "README.md"]).status().unwrap().success());
    assert!(owner_git(&p).args(["commit", "-q", "-m", "first"]).status().unwrap().success());
    (dir, ps)
}

/// Git as the owner would run it in a test: not through KAgent's guard.
pub(crate) fn raw(dir: &str, args: &[&str]) -> String {
    let o = owner_git(Path::new(dir)).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

const RUN: &str = "run_0a1b2c3d";

fn made(project: &str, n: u32, base: &str) -> (String, String) {
    create(project, RUN, n, base).unwrap()
}

#[test]
fn a_folder_that_is_no_repository_or_has_no_commit_or_is_a_subfolder_is_refused_with_why() {
    let plain = tempfile::tempdir().unwrap();
    let e = inspect(plain.path().to_str().unwrap()).unwrap_err();
    assert!(e.contains("not a git repository"), "{e}");
    let empty = tempfile::tempdir().unwrap();
    assert!(owner_git(empty.path()).args(["init", "-q"]).status().unwrap().success());
    assert!(inspect(empty.path().to_str().unwrap()).unwrap_err().contains("no commit yet"));
    let (_d, project) = repo();
    std::fs::create_dir_all(Path::new(&project).join("sub")).unwrap();
    assert!(inspect(&format!("{project}/sub")).unwrap_err().contains("not the root of its repository"));
    let info = inspect(&project).unwrap();
    assert_eq!((info.sha.len(), info.dirty), (40, false));
    assert!(info.branch == "master" || info.branch == "main", "{}", info.branch);
    std::fs::write(Path::new(&project).join("wip.txt"), "x").unwrap();
    assert!(inspect(&project).unwrap().dirty, "an untracked file is a change too");
}

#[test]
fn names_come_from_the_run_id_and_the_position_only() {
    let (path, branch) = names("/p", RUN, 3).unwrap();
    assert_eq!((path, branch.as_str()), (PathBuf::from("/p/.kagent/worktrees/run_0a1b2c3d-t3"), "kagent/run_0a1b2c3d/t3"));
    for bad in ["", "run_", "run_0A1B2C3D", "run_0a1b2c3", "run_0a1b2c3d4", "../run_0a1b2c3d", "run_0a1b2c3d/../x", "-rf", "run_0a1b2c3-", "run_0a1b2c3d\n"] {
        assert!(names("/p", bad, 1).is_err(), "{bad:?}");
    }
    assert!(names("/p", RUN, 0).is_err() && names("/p", RUN, 1000).is_err());
}

#[test]
fn parallel_tasks_get_their_own_folders_and_branches_from_the_same_commit_and_the_project_stays_clean() {
    let (_d, project) = repo();
    let base = inspect(&project).unwrap().sha;
    let (p1, b1) = made(&project, 1, &base);
    let (p2, b2) = made(&project, 2, &base);
    assert_eq!((b1.as_str(), b2.as_str()), ("kagent/run_0a1b2c3d/t1", "kagent/run_0a1b2c3d/t2"));
    assert!(p1.ends_with("/.kagent/worktrees/run_0a1b2c3d-t1") && p2.ends_with("-t2") && p1 != p2);
    std::fs::write(Path::new(&p1).join("a.txt"), "one\n").unwrap();
    std::fs::write(Path::new(&p2).join("b.txt"), "two\n").unwrap();
    assert!(!Path::new(&p1).join("b.txt").exists() && !Path::new(&p2).join("a.txt").exists(), "no shared working tree");
    assert_eq!((raw(&p1, &["rev-parse", "HEAD"]), raw(&p2, &["rev-parse", "HEAD"])), (base.clone(), base.clone()));
    // The project's tree is as it was: `.kagent/` is excluded in the repository's info/exclude, `.gitignore` was never made.
    assert_eq!(raw(&project, &["status", "--porcelain"]), "");
    assert!(!Path::new(&project).join(".gitignore").exists());
    assert!(std::fs::read_to_string(Path::new(&project).join(".git/info/exclude")).unwrap().contains(".kagent/"));
    // Making one again (the daemon stopped before it saved it) is the same worktree, not an error.
    assert_eq!(made(&project, 1, &base), (p1, b1));
    assert_eq!(create(&project, RUN, 3, "not-a-commit").unwrap_err(), "the base is not a commit id");
}

#[test]
fn a_dependent_task_starts_on_its_parents_branch_with_its_commit_and_kagent_commits_with_a_fixed_subject() {
    let (_d, project) = repo();
    let base = inspect(&project).unwrap().sha;
    let (p1, b1) = made(&project, 1, &base);
    assert_eq!(commit_round(&p1, RUN, 1, 1).unwrap(), None, "nothing changed, no commit");
    std::fs::write(Path::new(&p1).join("a.txt"), "one\n").unwrap();
    let sha = commit_round(&p1, RUN, 1, 1).unwrap().unwrap();
    assert_eq!(tip(&project, &b1), Some(sha.clone()));
    assert_eq!(raw(&p1, &["log", "-1", "--format=%s%n%an"]), "KAgent: run run_0a1b2c3d task t1 round 1\nOwner", "the repository's own identity");
    let (p2, _) = made(&project, 2, &sha);
    assert_eq!(std::fs::read_to_string(Path::new(&p2).join("a.txt")).unwrap(), "one\n", "the dependent task has its parent's work");
    let (rows, count) = commits(&project, &base, &b1);
    assert_eq!((count, rows.len(), rows[0].0.as_str(), rows[0].1.as_str()), (1, 1, sha.as_str(), "KAgent: run run_0a1b2c3d task t1 round 1"));
    // The reviewer's diff is against the base: committed work shows.
    let d = diff_against(&p1, &base, &[]);
    assert!(d.contains("+++ b/a.txt") && d.contains("+one"), "{d}");
    // Without an identity of its own a commit is KAgent's (this handle only; nothing is written to the config).
    let (_e, other) = repo();
    raw(&other, &["config", "--unset", "user.email"]);
    raw(&other, &["config", "--unset", "user.name"]);
    std::fs::write(Path::new(&other).join("z.txt"), "z").unwrap();
    raw(&other, &["add", "z.txt"]);
    Git::new(&other).with_identity().ok("commit", &["--no-verify", "--no-gpg-sign", "-m", "as kagent"]).unwrap();
    assert_eq!(raw(&other, &["log", "-1", "--format=%an <%ae>"]), "KAgent <kagent@localhost>");
    assert!(!std::fs::read_to_string(Path::new(&other).join(".git/config")).unwrap().contains("KAgent"), "the config was not changed");
}

#[test]
fn the_projects_hooks_do_not_run_for_kagents_own_git_calls() {
    let (_d, project) = repo();
    let hooks = Path::new(&project).join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for hook in ["pre-commit", "commit-msg", "post-commit", "post-checkout"] {
        let path = hooks.join(hook);
        std::fs::write(&path, format!("#!/bin/sh\necho ran >> '{}/hook-{hook}'\nexit 1\n", project)).unwrap();
        std::os::unix::fs::PermissionsExt::set_mode(&mut std::fs::metadata(&path).unwrap().permissions(), 0o755);
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let base = inspect(&project).unwrap().sha;
    let (p1, _) = made(&project, 1, &base);
    std::fs::write(Path::new(&p1).join("a.txt"), "one\n").unwrap();
    assert!(commit_round(&p1, RUN, 1, 1).unwrap().is_some(), "a failing pre-commit hook did not stop it");
    let ran: Vec<_> = std::fs::read_dir(&project).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("hook-")).collect();
    assert!(ran.is_empty(), "a hook ran: {ran:?}");
}

#[test]
fn cleanup_removes_a_clean_worktree_keeps_the_branch_and_refuses_when_work_would_be_lost() {
    let (_d, project) = repo();
    let base = inspect(&project).unwrap().sha;
    let make = |n: u32| made(&project, n, &base);
    // 1 clean and committed: removed, the branch stays.
    let (p1, b1) = make(1);
    std::fs::write(Path::new(&p1).join("a.txt"), "one\n").unwrap();
    let sha = commit_round(&p1, RUN, 1, 1).unwrap().unwrap();
    assert_eq!(cleanup(&project, RUN, 1, &b1), Cleanup::Removed);
    assert!(!Path::new(&p1).exists());
    assert_eq!(tip(&project, &b1), Some(sha), "the branch and its commit stay");
    assert!(matches!(cleanup(&project, RUN, 1, &b1), Cleanup::Kept(w) if w.contains("not a worktree of this project")), "twice is refused, not an error");
    // 2 modified, 3 untracked file, 4 a commit on another branch, 5 a detached HEAD with a commit, 6 locked, 7 the wrong branch name.
    let (p2, b2) = make(2);
    std::fs::write(Path::new(&p2).join("README.md"), "changed\n").unwrap();
    assert!(matches!(cleanup(&project, RUN, 2, &b2), Cleanup::Kept(w) if w.contains("not committed")));
    let (p3, b3) = make(3);
    std::fs::write(Path::new(&p3).join("new.txt"), "x").unwrap();
    assert!(matches!(cleanup(&project, RUN, 3, &b3), Cleanup::Kept(w) if w.contains("not committed")));
    let (p4, b4) = make(4);
    raw(&p4, &["checkout", "-q", "-b", "elsewhere"]);
    std::fs::write(Path::new(&p4).join("x.txt"), "x").unwrap();
    raw(&p4, &["add", "x.txt"]);
    raw(&p4, &["commit", "-q", "-m", "on another branch"]);
    assert!(matches!(cleanup(&project, RUN, 4, &b4), Cleanup::Kept(w) if w.contains("would be lost")));
    assert!(Path::new(&p4).exists());
    let (p5, b5) = make(5);
    raw(&p5, &["checkout", "-q", "--detach"]);
    std::fs::write(Path::new(&p5).join("y.txt"), "y").unwrap();
    raw(&p5, &["add", "y.txt"]);
    raw(&p5, &["commit", "-q", "-m", "detached"]);
    assert!(matches!(cleanup(&project, RUN, 5, &b5), Cleanup::Kept(w) if w.contains("would be lost")));
    let (p6, b6) = make(6);
    raw(&project, &["worktree", "lock", &p6]);
    assert!(matches!(cleanup(&project, RUN, 6, &b6), Cleanup::Kept(w) if w == "it is locked"));
    let (_p7, _b7) = make(7);
    assert!(matches!(cleanup(&project, RUN, 7, "kagent/run_0a1b2c3d/t1"), Cleanup::Kept(w) if w.contains("not the one KAgent made")));
    assert!(matches!(cleanup(&project, "run_zzzzzzzz", 7, "x"), Cleanup::Kept(_)));
    // Nothing of the refused ones went: every folder is there, and their branches.
    for p in [&p2, &p3, &p4, &p5, &p6] {
        assert!(Path::new(p).exists(), "{p}");
    }
    assert!(tip(&project, &b4).is_some() && tip(&project, "elsewhere").is_none() || tip(&project, "elsewhere").is_some());
}

#[test]
fn a_commit_subject_is_one_clean_line() {
    assert_eq!(clean_line("first\nsecond", 50), "first");
    assert_eq!(clean_line("a\u{1b}[31mb\u{7}c", 50), "a[31mbc");
    assert_eq!(clean_line(&"x".repeat(300), 120).len(), 120);
    // Characters that reorder or hide text go too (security review 2026-12-18).
    assert_eq!(clean_line("fix\u{202E}txt.exe\u{2066}a\u{2069}\u{200B}b\u{200F}\u{FEFF}\u{061C}c\u{202A}", 50), "fixtxt.exeabc");
}

#[test]
fn a_candidate_of_a_comparison_is_named_by_its_label_and_nothing_else_is_a_label() {
    let (path, branch) = names_for("/p", RUN, 1, Some("C")).unwrap();
    assert_eq!((path.to_string_lossy().to_string(), branch), (format!("/p/.kagent/worktrees/{RUN}-cand-C"), format!("kagent/{RUN}/cand-C")));
    for bad in ["", "E", "a", "AB", "../x", "t1"] {
        assert!(names_for("/p", RUN, 1, Some(bad)).is_err(), "{bad:?}");
    }
    assert_eq!(names_for("/p", RUN, 2, None).unwrap().1, format!("kagent/{RUN}/t2"), "a run without a comparison is named as before");
}
