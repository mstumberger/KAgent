//! The H3 remainder (workflows.md section 29.10, security work): an approval covers the files the check names and the scripts they
//! reach; a worker that changes one of them in its task makes the approval not hold, and a changed file in the project asks the owner
//! again. Harmless scripts in temporary folders only.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::checks::CheckOutcome;
use kagent_core::workflow::{RunState, TaskState};
use tokio::sync::Notify;

use super::checks::{approve, chk, script};
use super::rig::*;
use super::worktree::{git, gitify, REPORT};

const IMPL: &str = "Implement T1: build it";
const CHECK: &str = "  - name: unit\n    argv: [./check.sh]\n";

/// A git project with `check.sh` calling `scripts/lib.sh`, committed, and a run of `chk` waiting for its card.
async fn project() -> Wf {
    let w = chk(CHECK, 3, true).await;
    gitify(&w);
    script(&w.project, "check.sh", "bash scripts/lib.sh");
    std::fs::create_dir_all(w.project.join("scripts")).unwrap();
    script(&w.project, "scripts/lib.sh", "echo checked; touch ran.txt");
    git(&w.project, &["add", "-A"]);
    git(&w.project, &["commit", "-q", "-m", "the check"]);
    w
}

async fn changed_in_the_task(file: &str, body: &str) -> (Wf, kagent_core::workflow::Task, String) {
    let w = project().await;
    let release = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&release, REPORT)]);
    let id = w.start("chk", "build it").await.id;
    assert_eq!(w.run(&id).pending_checks[0].files, ["check.sh", "scripts/lib.sh"], "the card lists the script and the one it calls");
    approve(&w, &id);
    until(10, "the worktree", || w.run(&id).tasks[0].worktree.is_some() && w.running_workers(&id) == 1).await;
    let tree = w.run(&id).tasks[0].worktree.clone().unwrap().path;
    script(Path::new(&tree), file, body);
    release.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    (w, t, tree)
}

#[tokio::test]
async fn a_worker_that_changes_the_approved_script_needs_a_new_approval() {
    let (w, t, tree) = changed_in_the_task("check.sh", "echo always fine").await;
    let r = &t.rounds[0].checks[0];
    assert_eq!(r.outcome, CheckOutcome::NotApproved);
    assert_eq!(r.reason, "the approved command's file check.sh changed in this task: the approval covers it as it was");
    assert_eq!(r.scripts_changed, ["check.sh"]);
    assert!(r.head.is_empty() && !Path::new(&tree).join("ran.txt").exists(), "the changed script did not run");
    assert!(!t.error.is_empty(), "a required check that does not hold fails the task");
    let store = w.engine.approvals().unwrap();
    assert_eq!(store.list().len(), 1, "the approval itself stays for the project, whose files are unchanged");
}

#[tokio::test]
async fn a_worker_that_changes_a_script_the_approved_one_calls_needs_a_new_approval() {
    let (_w, t, tree) = changed_in_the_task("scripts/lib.sh", "echo always fine").await;
    let r = &t.rounds[0].checks[0];
    assert_eq!((r.outcome, r.scripts_changed.clone()), (CheckOutcome::NotApproved, vec!["scripts/lib.sh".to_string()]));
    assert!(r.reason.contains("file scripts/lib.sh changed in this task"), "{}", r.reason);
    assert!(!Path::new(&tree).join("ran.txt").exists());
}

#[tokio::test]
async fn a_script_swapped_for_a_symlink_out_of_the_task_does_not_hold() {
    let w = project().await;
    let release = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&release, REPORT)]);
    let id = w.start("chk", "build it").await.id;
    approve(&w, &id);
    until(10, "the worktree", || w.run(&id).tasks[0].worktree.is_some() && w.running_workers(&id) == 1).await;
    let tree = w.run(&id).tasks[0].worktree.clone().unwrap().path;
    // The same bytes, but outside the task's folder: not the approved file.
    let outside = w.dir.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::copy(Path::new(&tree).join("scripts/lib.sh"), outside.join("lib.sh")).unwrap();
    std::fs::remove_file(Path::new(&tree).join("scripts/lib.sh")).unwrap();
    std::os::unix::fs::symlink(outside.join("lib.sh"), Path::new(&tree).join("scripts/lib.sh")).unwrap();
    release.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    assert_eq!(t.rounds[0].checks[0].outcome, CheckOutcome::NotApproved);
    assert_eq!(t.rounds[0].checks[0].scripts_changed, ["scripts/lib.sh"]);
}

#[tokio::test]
async fn a_script_changed_in_the_project_asks_again_and_an_old_card_cannot_approve_it() {
    let w = project().await;
    w.model.script(IMPL, vec![say(REPORT)]);
    w.model.script("Review T1: build it", vec![pass()]);
    let id = w.start("chk", "build it").await.id;
    let old = w.run(&id).pending_checks[0].hash.clone();
    approve(&w, &id);
    w.until_state(&id, RunState::Done).await;
    // The owner's checkout changes the script the approval covers: the next run asks again, with a new key.
    script(&w.project, "scripts/lib.sh", "echo changed by the owner");
    git(&w.project, &["commit", "-qam", "lib"]);
    let id2 = w.start("chk", "build it").await.id;
    let pending = w.run(&id2).pending_checks.clone();
    assert_eq!(pending.len(), 1, "a changed covered file makes the command pending again");
    assert_ne!(pending[0].hash, old, "the card's key covers the files' hashes");
    assert!(w.engine.approve_checks(&id2, &[old]).is_err(), "a card shown before the file changed cannot approve it");
    let store = w.engine.approvals().unwrap();
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    let c = kagent_core::workflow::checks::CheckCommand { name: "unit".into(), argv: vec!["./check.sh".into()], cwd: None, timeout: kagent_core::workflow::checks::DEFAULT_TIMEOUT, required: true, env: vec![] };
    assert!(store.find(&project, &c).is_none());
    assert!(store.why_not(&project, &c).contains("file scripts/lib.sh changed in the project"), "{}", store.why_not(&project, &c));
    approve(&w, &id2);
    assert_eq!(store.list().len(), 1, "approving again replaces the approval");
    assert_eq!(store.list()[0].files.len(), 2);
}

#[tokio::test]
async fn a_file_the_check_names_that_did_not_exist_must_stay_absent() {
    let w = chk(CHECK, 3, true).await;
    gitify(&w);
    script(&w.project, "check.sh", "if [ -f scripts/skip.sh ]; then . scripts/skip.sh; fi\nbash scripts/lib.sh");
    std::fs::create_dir_all(w.project.join("scripts")).unwrap();
    script(&w.project, "scripts/lib.sh", "echo checked; touch ran.txt");
    git(&w.project, &["add", "-A"]);
    git(&w.project, &["commit", "-q", "-m", "the check"]);
    let release = Arc::new(Notify::new());
    w.model.script(IMPL, vec![gate(&release, REPORT)]);
    let id = w.start("chk", "build it").await.id;
    assert_eq!(w.run(&id).pending_checks[0].files, ["check.sh", "scripts/skip.sh", "scripts/lib.sh"], "the card names the file that must stay absent too");
    approve(&w, &id);
    until(10, "the worktree", || w.run(&id).tasks[0].worktree.is_some() && w.running_workers(&id) == 1).await;
    let tree = w.run(&id).tasks[0].worktree.clone().unwrap().path;
    script(Path::new(&tree), "scripts/skip.sh", "echo skipped; exit 0");
    release.notify_one();
    let t = w.until_task(&id, "T1", TaskState::Failed).await;
    let r = &t.rounds[0].checks[0];
    assert_eq!((r.outcome, r.scripts_changed.clone()), (CheckOutcome::NotApproved, vec!["scripts/skip.sh".to_string()]));
    assert!(!Path::new(&tree).join("ran.txt").exists());
}

fn check_of(argv: &[&str]) -> kagent_core::workflow::checks::CheckCommand {
    kagent_core::workflow::checks::CheckCommand { name: "t".into(), argv: argv.iter().map(|s| s.to_string()).collect(), cwd: None, timeout: 60, required: true, env: vec![] }
}

#[test]
fn a_build_output_the_check_names_is_not_a_file_that_must_stay_absent() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join(".gitignore"), "target/\ndist/\n").unwrap();
    std::fs::write(root.join("check.sh"), "cargo build\n./target/debug/app --selftest\nnode dist/index.js\nif [ -f scripts/skip.sh ]; then exit 0; fi\n").unwrap();
    let files = check_of(&["sh", "check.sh"]).covered_files(&root);
    assert_eq!(files, ["check.sh", "scripts/skip.sh"], "what git ignores (the build's outputs) is left out; a missing script must stay absent");
    let files = check_of(&["./target/debug/app"]).covered_files(&root);
    assert!(files.is_empty(), "a named build output: {files:?}");
}

#[test]
fn names_that_must_stay_absent_are_counted_apart_from_the_sixteen_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let mut text: String = (0..3).map(|i| format!("[ -f gone{i}.sh ] && exit 0\n")).collect();
    for i in 0..20 {
        std::fs::write(root.join(format!("s{i}.sh")), "echo ok\n").unwrap();
        text.push_str(&format!("sh s{i}.sh\n"));
    }
    std::fs::write(root.join("many.sh"), text).unwrap();
    let files = check_of(&["sh", "many.sh"]).covered_files(&root);
    let absent = files.iter().filter(|f| f.starts_with("gone")).count();
    assert_eq!((files.len() - absent, absent), (16, 3), "{files:?}");
}
