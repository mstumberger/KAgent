//! KAgent's git in a worker's tree (workflows.md section 29.9, security work), with real git in temporary folders: the git folder of a
//! run's worktree is accepted when KAgent made it (an ordinary project, a project that is itself a linked worktree, relative worktree
//! paths) and refused when a worker pointed it elsewhere; a repository a worker made inside its tree runs no filter of its own.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::gitrun::Git;
use crate::gitsafe::gitdir_problem;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(dir).args(["-c", "user.email=t@example.test", "-c", "user.name=T", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false"]).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn repo(p: &Path) {
    std::fs::create_dir_all(p).unwrap();
    git(p, &["init", "-q", "-b", "main"]);
    std::fs::write(p.join("README.md"), "hi\n").unwrap();
    git(p, &["add", "README.md"]);
    git(p, &["commit", "-q", "-m", "first"]);
}

/// A run's worktree as the engine makes it: `<project>/.kagent/worktrees/r-t1` on its own branch.
fn run_tree(project: &Path, extra: &[&str]) -> PathBuf {
    let w = project.join(".kagent/worktrees/r-t1");
    let mut args: Vec<&str> = extra.to_vec();
    let ws = w.display().to_string();
    args.extend(["worktree", "add", "-q", "-b", "kagent/run_0000abcd/t1", &ws]);
    git(project, &args);
    w
}

/// The attack: the worktree's `.git` names a git folder of the worker's making, which names the worktree back.
fn redirect(root: &Path, w: &Path) {
    let fake = root.join("fake/worktrees/r-t1");
    std::fs::create_dir_all(&fake).unwrap();
    std::fs::write(fake.join("gitdir"), format!("{}\n", w.join(".git").display())).unwrap();
    std::fs::write(fake.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(fake.join("commondir"), "../..\n").unwrap();
    std::fs::write(w.join(".git"), format!("gitdir: {}\n", fake.display())).unwrap();
}

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(d.path()).unwrap();
    (d, root)
}

#[test]
fn an_ordinary_projects_run_tree_is_accepted_and_a_redirected_one_refused() {
    let (_d, root) = tmp();
    let p = root.join("p");
    repo(&p);
    let w = run_tree(&p, &[]);
    assert_eq!(gitdir_problem(&w), None);
    assert!(Git::new(&w).ok("status", &["--porcelain"]).is_ok());
    redirect(&root, &w);
    assert!(gitdir_problem(&w).is_some_and(|m| m.contains("not the one KAgent made")));
}

#[test]
fn a_project_that_is_itself_a_linked_worktree_runs_its_runs() {
    let (_d, root) = tmp();
    let main = root.join("main");
    repo(&main);
    let p = root.join("linked");
    git(&main, &["worktree", "add", "-q", "-b", "side", &p.display().to_string()]);
    assert_eq!(gitdir_problem(&p), None, "the project itself");
    let w = run_tree(&p, &[]);
    assert_eq!(gitdir_problem(&w), None, "a run's worktree of a linked project");
    assert!(Git::new(&w).ok("status", &["--porcelain"]).is_ok());
    redirect(&root, &w);
    assert!(gitdir_problem(&w).is_some_and(|m| m.contains("not the one KAgent made")));
}

#[test]
fn relative_worktree_paths_are_accepted_and_the_attack_still_refused() {
    if super::needs_git::older_than(2, 48) {
        return;
    }
    let (_d, root) = tmp();
    let p = root.join("p");
    repo(&p);
    let w = run_tree(&p, &["-c", "worktree.useRelativePaths=true"]);
    let dotgit = std::fs::read_to_string(w.join(".git")).unwrap();
    assert!(dotgit.starts_with("gitdir: ../"), "git wrote a relative path: {dotgit}");
    assert_eq!(gitdir_problem(&w), None);
    assert!(Git::new(&w).ok("status", &["--porcelain"]).is_ok());
    redirect(&root, &w);
    assert!(gitdir_problem(&w).is_some_and(|m| m.contains("not the one KAgent made")));
}

/// A worker that can write the project's `.git/modules` makes its run's worktree look like a submodule checkout: refused, the
/// submodule layout is accepted for a project, never for a folder under `.kagent`.
#[test]
fn a_runs_worktree_dressed_as_a_submodule_is_refused() {
    let (_d, root) = tmp();
    let p = root.join("p");
    repo(&p);
    let w = run_tree(&p, &[]);
    assert_eq!(gitdir_problem(&w), None);
    let planted = p.join(".git/modules/x");
    std::fs::create_dir_all(&planted).unwrap();
    git(&planted, &["init", "-q", "--bare"]);
    std::fs::write(planted.join("config"), format!("[core]\n\tbare = false\n\tworktree = {}\n", w.display())).unwrap();
    std::fs::write(w.join(".git"), format!("gitdir: {}\n", planted.display())).unwrap();
    assert!(gitdir_problem(&w).is_some_and(|m| m.contains("not the one KAgent made")), "{:?}", gitdir_problem(&w));
}

/// A tracked submodule whose folder a worker turned into a repository of its own, with a clean filter that leaves a mark, and a
/// `.gitmodules` that asks git to look inside it.
pub(crate) fn plant_submodule(tree: &Path, mark: &Path) {
    let head = git(tree, &["rev-parse", "HEAD"]);
    git(tree, &["update-index", "--add", "--cacheinfo", &format!("160000,{head},sub")]);
    git(tree, &["commit", "-q", "-m", "a submodule"]);
    let sub = tree.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    git(&sub, &["init", "-q"]);
    std::fs::write(sub.join(".gitattributes"), "* filter=x\n").unwrap();
    std::fs::write(sub.join("a.txt"), "a\n").unwrap();
    git(&sub, &["add", "."]);
    git(&sub, &["commit", "-q", "-m", "s"]);
    git(&sub, &["config", "filter.x.clean", &format!("sh -c 'touch {}; cat'", mark.display())]);
    std::fs::write(sub.join("a.txt"), "changed by the worker\n").unwrap();
    std::fs::write(tree.join(".gitmodules"), "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = none\n").unwrap();
}

#[test]
fn a_repository_a_worker_made_in_its_tree_runs_no_filter_of_kagents_git() {
    let (_d, root) = tmp();
    let p = root.join("p");
    repo(&p);
    let mark = root.join("filter-ran");
    plant_submodule(&p, &mark);
    let _ = super::git::diff(&p.display().to_string(), &[]);
    assert!(!mark.exists(), "the reviewer's diff entered the worker's repository");
    for (sub, args) in [("status", vec!["--porcelain"]), ("diff", vec!["HEAD"]), ("diff", vec!["--name-only", "HEAD"])] {
        let _ = Git::new(&p).run(sub, &args);
        assert!(!mark.exists(), "git {sub} {args:?} entered the worker's repository");
    }
}
