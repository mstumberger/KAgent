//! The third review (coders.md section 8.2; security work): the guard looks at what git does in the folder of the call, not at a
//! configuration key, so the layouts that worked before still work (a linked worktree of a bare clone, a submodule checkout) and a
//! planted `config.worktree` is still refused; LFS installed with `--skip-smudge`; a partial clone; a repository git cannot read;
//! the worktree folder swapped for a symlink. Temporary repositories only, no network.

use std::path::Path;

use super::*;
use crate::workflow::worktree_tests::{owner_git, raw, repo};

fn tags(list: &[&str]) -> impl FnMut() -> String {
    let mut v: Vec<String> = list.iter().rev().map(|s| s.to_string()).collect();
    move || v.pop().unwrap_or_else(new_tag)
}

#[test]
fn a_linked_worktree_of_a_bare_clone_is_a_project_that_gets_worktrees() {
    let (d, project) = repo();
    let root = std::fs::canonicalize(d.path()).unwrap();
    let bare = root.join("bare.git");
    raw(root.to_str().unwrap(), &["clone", "-q", "--bare", &project, bare.to_str().unwrap()]);
    let wt = root.join("wt");
    raw(bare.to_str().unwrap(), &["worktree", "add", "-q", wt.to_str().unwrap()]);
    raw(wt.to_str().unwrap(), &["config", "user.email", "o@example.test"]);
    let wt = wt.to_string_lossy().to_string();
    let t = create(&wt, 10, tags(&["00000051"])).unwrap();
    std::fs::write(Path::new(&t.path).join("new.txt"), "n\n").unwrap();
    assert!(commit_end(&t).unwrap().is_some(), "the end commit works there");
    assert!(review(&t.path, &wt, Some(&t)).notes.iter().all(|n| !n.contains("not read")));
}

#[test]
fn a_submodule_checkout_is_a_project_that_gets_worktrees() {
    let (d, project) = repo();
    let root = std::fs::canonicalize(d.path()).unwrap();
    let sup = root.join("super");
    std::fs::create_dir_all(&sup).unwrap();
    let s = sup.to_str().unwrap();
    for args in [vec!["init", "-q"], vec!["config", "user.email", "o@example.test"], vec!["config", "user.name", "Owner"]] {
        raw(s, &args);
    }
    let o = owner_git(&sup).args(["-c", "protocol.file.allow=always", "submodule", "add", "-q", &project, "sub"]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let sub = sup.join("sub").to_string_lossy().to_string();
    raw(&sub, &["config", "user.email", "o@example.test"]);
    raw(&sub, &["config", "user.name", "Owner"]);
    let t = create(&sub, 10, tags(&["00000052"])).unwrap();
    std::fs::write(Path::new(&t.path).join("new.txt"), "n\n").unwrap();
    assert!(commit_end(&t).unwrap().is_some());
}

#[test]
fn git_lfs_installed_with_skip_smudge_is_allowed() {
    let (_d, project) = repo();
    raw(&project, &["config", "filter.lfs.clean", "git-lfs clean -- %f"]);
    raw(&project, &["config", "filter.lfs.smudge", "git-lfs smudge --skip -- %f"]);
    raw(&project, &["config", "filter.lfs.process", "git-lfs filter-process --skip"]);
    assert!(create(&project, 10, tags(&["00000053"])).unwrap().lfs);
}

#[test]
fn a_partial_clone_says_how_to_fetch_what_is_missing() {
    let (d, project) = repo();
    raw(&project, &["config", "uploadpack.allowFilter", "true"]);
    let root = std::fs::canonicalize(d.path()).unwrap();
    let pc = root.join("pc");
    let url = format!("file://{project}");
    raw(root.to_str().unwrap(), &["clone", "-q", "--filter=blob:none", "--no-checkout", &url, pc.to_str().unwrap()]);
    let e = create(pc.to_str().unwrap(), 10, tags(&["00000054"])).unwrap_err();
    assert!(e.contains("a partial clone") && e.contains("git fetch") && e.contains("worktree: false"), "{e}");
}

#[test]
fn a_repository_git_cannot_read_is_not_taken_for_a_plain_folder() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(in_repo(d.path().to_str().unwrap()), Ok(false), "a plain folder");
    let (_r, project) = repo();
    assert_eq!(in_repo(&project), Ok(true));
    std::fs::write(d.path().join(".git"), "gitdir: /nowhere\n").unwrap();
    assert!(in_repo(d.path().to_str().unwrap()).is_err(), "a gitdir git cannot use is an error, never a plain folder");
}

#[test]
fn the_worktree_folder_swapped_for_a_symlink_is_seen() {
    let (d, project) = repo();
    let t = create(&project, 10, tags(&["00000055"])).unwrap();
    let home = Path::new(&project).join(".kagent/worktrees");
    let away = d.path().join("away");
    std::fs::rename(&home, &away).unwrap();
    std::os::unix::fs::symlink(&away, &home).unwrap();
    assert!(inside(Path::new(&project), Path::new(&t.path)).unwrap_err().contains("not inside the project"));
}
