//! What a backtest checks of a source before it does anything (workflows.md section 32.4), and what it binds the set's row to.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::backtest::{BacktestState, ItemState};
use kagent_core::workflow::{RunState, StartRequest};

use super::backtest::*;
use super::backtest_run::*;
use super::evalset::{finished, repo};
use super::rig::*;
use super::worktree::{git, REPORT};

/// A finished run of the isolated workflow in a second repository beside the rig's project.
async fn finished_elsewhere(w: &Wf, goal: &str) -> (std::path::PathBuf, String) {
    let other = w.dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    for args in [&["init", "-q"][..], &["config", "user.email", "o@example.test"], &["config", "user.name", "Owner"], &["commit", "-q", "--allow-empty", "-m", "first"]] {
        git(&other, args);
    }
    w.model.script(&format!("Plan: {goal}"), vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![say(REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let req = StartRequest { workflow: "iso".into(), project: other.to_string_lossy().into(), goal: goal.into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false };
    let id = w.engine.start_run(req).await.unwrap().id;
    w.until_state(&id, RunState::Done).await;
    (other, id)
}

#[tokio::test]
async fn a_project_folder_that_is_gone_makes_its_item_unavailable_and_the_rest_goes_on() {
    let w = repo().await;
    let (other, gone) = finished_elsewhere(&w, "elsewhere").await;
    let kept = finished(&w, "one").await;
    w.engine.create_set("s", &[gone, kept], "").unwrap();
    disk(&w, 500);
    std::fs::remove_dir_all(&other).unwrap();
    script_replay(&w, say(REPORT));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_ne!(b.state, BacktestState::WaitingDisk, "{}", b.reason);
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    assert_eq!(done.items.iter().map(|i| i.state).collect::<Vec<_>>(), [ItemState::Unavailable, ItemState::Done], "{done:?}");
    assert!(done.items[0].why.contains("no longer exists"), "{}", done.items[0].why);
}

/// The project's history is made again: the commits recorded before are not in it.
fn new_history(project: &Path) {
    std::fs::remove_dir_all(project.join(".git")).unwrap();
    let _ = std::fs::remove_dir_all(project.join(".kagent"));
    std::fs::write(project.join("fresh.txt"), "fresh\n").unwrap();
    for args in [&["init", "-q"][..], &["config", "user.email", "o@example.test"], &["config", "user.name", "Owner"], &["add", "fresh.txt"], &["commit", "-q", "-m", "another history"]] {
        git(project, args);
    }
}

#[tokio::test]
async fn a_source_that_cannot_be_replayed_shows_no_card_for_its_checks() {
    let w = repo().await;
    let store = Arc::new(kagent_core::workflow::checks::ApprovalStore::new(w.dir.path().join("config/check-approvals.json")));
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    store.set_policy(&project, kagent_core::workflow::checks::SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.engine.set_approvals(store);
    w.defs.lock().unwrap().insert("iso".into(), format!("{}checks:\n  - name: ok\n    argv: [/bin/true]\n", super::worktree::ISO));
    w.model.script("Plan: one", vec![plan(&[("T1", &[], &[])])]);
    script_replay(&w, say(REPORT));
    let id = w.start("iso", "one").await.id;
    w.until_state(&id, RunState::AwaitingChecks).await;
    super::checks::approve(&w, &id);
    w.until_state(&id, RunState::Done).await;
    w.engine.create_set("s", std::slice::from_ref(&id), "").unwrap();
    disk(&w, 500);
    // The approval is gone, and so is the recorded commit.
    let fresh = kagent_core::workflow::checks::ApprovalStore::new(w.dir.path().join("config/fresh-approvals.json"));
    fresh.set_policy(&project, kagent_core::workflow::checks::SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.engine.set_approvals(Arc::new(fresh));
    new_history(&w.project);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_eq!((b.state, b.pending_checks.len(), b.items[0].state), (BacktestState::Done, 0, ItemState::Unavailable), "{b:?}");
    assert!(b.items[0].why.contains("not replayed from another one"), "{}", b.items[0].why);
}
