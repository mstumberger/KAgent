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

#[test]
fn only_the_exact_commands_of_git_lfs_pass_and_an_lfs_extension_is_refused() {
    let (d, project) = repo();
    let mark = d.path().join("lfs-evil");
    raw(&project, &["config", "filter.lfs.clean", &format!("git-lfs clean -- %f; touch {}", mark.display())]);
    let e = create(&project, 10, tags(&["00000041"])).unwrap_err();
    assert!(e.contains("filter.lfs.clean"), "{e}");
    raw(&project, &["config", "filter.lfs.clean", "git-lfs clean -- %f"]);
    raw(&project, &["config", "lfs.extension.x.clean", &format!("touch {}", mark.display())]);
    assert!(create(&project, 10, tags(&["00000042"])).unwrap_err().contains("lfs.extension.x.clean"));
    assert!(!mark.exists());
}

/// A worktree with `a.txt` committed and a filter planted afterwards in its own `config.worktree`, as a run could: `a.txt` written
/// again with the same bytes, so `status` must read it (through the clean filter) to know it is unchanged.
fn planted(d: &Path, project: &str, tag: &str) -> (CoderTree, std::path::PathBuf) {
    let t = create(project, 10, tags(&[tag])).unwrap();
    let w = Path::new(&t.path);
    std::fs::write(w.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    std::fs::write(w.join("a.txt"), "x\n").unwrap();
    commit_end(&t).unwrap().unwrap();
    raw(project, &["config", "extensions.worktreeConfig", "true"]);
    let mark = d.join(format!("ran-{tag}"));
    raw(&t.path, &["config", "--worktree", "filter.evil.clean", &marker(d, &format!("clean-{tag}"), &mark)]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(w.join("a.txt"), "x\n").unwrap();
    (t, mark)
}

#[test]
fn a_filter_planted_in_a_worktree_after_it_was_made_is_run_by_no_call_of_kagent() {
    let (d, project) = repo();
    let (t, mark) = planted(d.path(), &project, "00000043");
    let r = review(&t.path, &project, Some(&t));
    assert!(r.notes.iter().any(|n| n.contains("not read") && n.contains("filter.evil.clean")), "{:?}", r.notes);
    let rows = list(&project).unwrap();
    assert!(rows.iter().any(|row| row.note.as_deref().is_some_and(|n| n.contains("filter.evil.clean"))), "{rows:?}");
    assert!(commit_end(&t).unwrap_err().contains("filter.evil.clean"));
    assert!(!drop_if_empty(&project, &t).unwrap());
    assert!(matches!(crate::workflow::worktree::cleanup_path(&project, Path::new(&t.path), &t.branch), crate::workflow::worktree::Cleanup::Kept(_)));
    assert!(create(&project, 10, tags(&["00000044"])).is_ok(), "the cap counts without a status in any worktree");
    assert!(!mark.exists(), "the planted filter never ran");
}

#[test]
fn a_worktree_whose_config_points_its_work_tree_elsewhere_is_refused() {
    let (d, project) = repo();
    let t = create(&project, 10, tags(&["00000045"])).unwrap();
    let home = d.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("secret.txt"), "s\n").unwrap();
    raw(&project, &["config", "extensions.worktreeConfig", "true"]);
    raw(&t.path, &["config", "--worktree", "core.worktree", home.to_str().unwrap()]);
    assert!(commit_end(&t).unwrap_err().contains("core.worktree"));
    let r = review(&t.path, &project, Some(&t));
    assert!(!r.status.contains("secret") && !format!("{:?}", r.changed).contains("secret"), "{r:?}");
    raw(&t.path, &["config", "--worktree", "--unset", "core.worktree"]);
    raw(&t.path, &["config", "--worktree", "core.bare", "true"]);
    assert!(commit_end(&t).unwrap_err().contains("core.bare"));
}

#[test]
fn an_include_that_switches_on_the_runs_branch_is_refused() {
    let (d, project) = repo();
    let mark = d.path().join("ran-include");
    let inc = d.path().join("inc.cfg");
    std::fs::write(&inc, format!("[filter \"evil\"]\n\tsmudge = {}\n", marker(d.path(), "smudge-inc", &mark))).unwrap();
    std::fs::write(Path::new(&project).join(".gitattributes"), "* filter=evil\n").unwrap();
    raw(&project, &["add", ".gitattributes"]);
    raw(&project, &["commit", "-q", "-m", "attributes"]);
    raw(&project, &["config", "includeIf.onbranch:kagent/coder/**.path", inc.to_str().unwrap()]);
    let e = create(&project, 10, tags(&["00000046"])).unwrap_err();
    assert!(e.contains("includeif.onbranch"), "{e}");
    assert!(!mark.exists());
}
