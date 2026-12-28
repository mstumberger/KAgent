//! The backtest (workflows.md sections 32.5 and 32.6): one replay at a time, the disk floor, the cleanup, the checks, a restart, the
//! facts side by side. The replay itself is tested in backtest.rs.

use std::path::Path;
use std::sync::{Arc, Mutex};

use kagent_core::workflow::backtest::{Backtest, BacktestRequest, BacktestState, DiskFree, ItemState, GIB};
use kagent_core::workflow::budget::Limits;
use kagent_core::workflow::compare::estimate::Billing;
use kagent_core::workflow::compare::WorkerSpec;
use kagent_core::workflow::{EngineConfig, EngineError, Kind, RunState};
use tokio::sync::Notify;

use super::backtest::*;
use super::evalset::{finished, repo};
use super::rig::*;
use super::worktree::{git, REPORT};

/// A figure of free space the test sets: nothing is filled.
pub struct Free(pub Mutex<Option<u64>>);

impl DiskFree for Free {
    fn free_bytes(&self, path: &Path) -> Option<u64> {
        // As `df`: nothing is said about a path that is not there.
        self.0.lock().unwrap().filter(|_| path.is_dir())
    }
}

pub fn disk(w: &Wf, gb: u64) -> Arc<Free> {
    let free = Arc::new(Free(Mutex::new(Some(gb * GIB))));
    w.engine.set_disk(free.clone());
    free
}

/// A repository, a set of `goals` finished runs, plenty of free space.
pub async fn set_of(goals: &[&str]) -> (Wf, Vec<String>) {
    let w = repo().await;
    let mut ids = Vec::new();
    for g in goals {
        ids.push(finished(&w, g).await);
    }
    w.engine.create_set("s", &ids, "").unwrap();
    disk(&w, 500);
    (w, ids)
}

pub fn request(remove_worktrees: bool) -> BacktestRequest {
    BacktestRequest { set: "s".into(), revision: None, variant: other_model(), budget: budget(), remove_worktrees }
}

pub async fn until_state(w: &Wf, id: &str, state: BacktestState) -> Backtest {
    until_said(10, || format!("backtest {:?}", w.engine.backtest(id)), || w.engine.backtest(id).is_some_and(|b| b.state == state)).await;
    w.engine.backtest(id).unwrap()
}

/// The worktrees of the project that a replay made (the folders under `.kagent/worktrees`).
fn worktrees_of(w: &Wf, run: &str) -> usize {
    git(&w.project, &["worktree", "list", "--porcelain"]).lines().filter(|l| l.starts_with("worktree ") && l.contains(run)).count()
}

#[tokio::test]
async fn a_backtest_without_a_budget_is_refused() {
    let (w, _) = set_of(&["one"]).await;
    let runs = w.engine.list(None).len();
    let why = w.engine.start_backtest(BacktestRequest { budget: Limits::default(), ..request(true) }).await.unwrap_err().to_string();
    assert!(why.contains("needs a budget"), "{why}");
    assert!(w.engine.list_backtests().is_empty() && w.engine.list(None).len() == runs);
}

#[tokio::test]
async fn replays_run_one_at_a_time_and_one_backtest_at_a_time() {
    let (w, ids) = set_of(&["one", "two"]).await;
    let hold = Arc::new(Notify::new());
    script_replay(&w, gate(&hold, REPORT));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_eq!(b.items.iter().map(|i| (i.source.clone(), i.state)).collect::<Vec<_>>(), [(ids[0].clone(), ItemState::Running), (ids[1].clone(), ItemState::Queued)]);
    until(10, "the first replay's implementer", || w.model.of("Implement T1: Title T1").len() == 3).await;
    assert_eq!(w.engine.list(None).iter().filter(|r| r.backtest.is_some()).count(), 1);
    let second = w.engine.start_backtest(request(true)).await.unwrap_err();
    assert!(matches!(&second, EngineError::Conflict(m) if m.contains(&b.id)), "{second}");
    // The next replay is scripted before the first is let go.
    w.model.script("Implement T1: Title T1", vec![say(REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass(), pass()]);
    hold.notify_one();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    assert!(done.items.iter().all(|i| i.state == ItemState::Done && i.kept.is_empty() && i.replay.is_some()), "{done:?}");
    assert!(w.dir.path().join(format!("backtests/{}.json", b.id)).is_file());
}

#[tokio::test]
async fn worktrees_of_a_finished_replay_are_removed_and_the_branch_stays() {
    let (w, _) = set_of(&["one"]).await;
    script_replay(&w, say(REPORT));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    let replay = done.items[0].replay.clone().unwrap();
    assert_eq!(w.run(&replay).state, RunState::Done);
    assert_eq!(worktrees_of(&w, &replay), 0);
    let tree = w.run(&replay).tasks[0].worktree.clone().unwrap();
    assert!(!Path::new(&tree.path).exists());
    git(&w.project, &["rev-parse", "--verify", &format!("refs/heads/{}", tree.branch)]);
    // Without the tick they stay.
    script_replay(&w, say(REPORT));
    let b = w.engine.start_backtest(request(false)).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    assert_eq!(worktrees_of(&w, done.items[0].replay.as_ref().unwrap()), 1);
}

#[tokio::test]
async fn a_failed_and_a_stopped_replay_leave_no_worktree() {
    let (w, _) = set_of(&["one", "two"]).await;
    w.model.script("Implement T1: Title T1", vec![fail("the model fell over")]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    // The first fails; the second starts and is held, then the backtest is stopped.
    until(10, "the first replay ended", || w.engine.backtest(&b.id).is_some_and(|b| b.items[0].state == ItemState::Done)).await;
    let first = w.engine.backtest(&b.id).unwrap().items[0].replay.clone().unwrap();
    assert_eq!((w.run(&first).state, worktrees_of(&w, &first)), (RunState::Failed, 0));
    let stopped = w.engine.stop_backtest(&b.id).await.unwrap();
    assert_eq!(stopped.state, BacktestState::Stopped);
    for item in &stopped.items {
        if let Some(run) = &item.replay {
            assert!(w.run(run).state.is_final() && worktrees_of(&w, run) == 0, "{item:?}");
        }
    }
    assert!(w.engine.stop_backtest(&b.id).await.is_err());
}

#[tokio::test]
async fn stop_stops_the_running_replay_and_starts_no_more() {
    let (w, _) = set_of(&["one", "two"]).await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    until(10, "it works in its worktree", || w.run(&replay).tasks[0].worktree.is_some() && w.running_workers(&replay) == 1).await;
    let stopped = w.engine.stop_backtest(&b.id).await.unwrap();
    assert_eq!(stopped.items.iter().map(|i| i.state).collect::<Vec<_>>(), [ItemState::Stopped, ItemState::Stopped]);
    assert_eq!((w.run(&replay).state, worktrees_of(&w, &replay), stopped.items[1].replay.clone()), (RunState::Stopped, 0, None));
}

#[tokio::test]
async fn a_dirty_worktree_is_kept_and_listed() {
    let (w, _) = set_of(&["one"]).await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    until(10, "the worktree and its worker", || w.run(&replay).tasks[0].worktree.is_some() && w.running_workers(&replay) == 1).await;
    let tree = w.run(&replay).tasks[0].worktree.clone().unwrap();
    std::fs::write(Path::new(&tree.path).join("half.txt"), "half\n").unwrap();
    let stopped = w.engine.stop_backtest(&b.id).await.unwrap();
    assert!(Path::new(&tree.path).join("half.txt").is_file(), "never forced");
    assert_eq!(stopped.items[0].kept.len(), 1);
    assert!(stopped.items[0].kept[0].contains("not committed"), "{:?}", stopped.items[0].kept);
}

#[tokio::test]
async fn under_the_free_space_floor_it_waits_and_goes_on_after_continue() {
    let (w, _) = set_of(&["one"]).await;
    let free = disk(&w, 59);
    let runs = w.engine.list(None).len();
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_eq!((b.state, b.disk.map(|d| (d.free_gb, d.need_gb))), (BacktestState::WaitingDisk, Some((Some(59), 60))));
    assert_eq!(w.engine.list(None).len(), runs, "nothing started");
    // Still too little: it waits again. A figure that cannot be read is too little too.
    *free.0.lock().unwrap() = None;
    let again = w.engine.continue_backtest(&b.id).await.unwrap();
    assert_eq!((again.state, again.disk.map(|d| d.free_gb)), (BacktestState::WaitingDisk, Some(None)));
    // The floor is the setting.
    *free.0.lock().unwrap() = Some(59 * GIB);
    w.engine.set_config(EngineConfig { backtest_min_free_gb: 50, ..w.engine.config() });
    script_replay(&w, say(REPORT));
    w.engine.continue_backtest(&b.id).await.unwrap();
    until_state(&w, &b.id, BacktestState::Done).await;
}

#[tokio::test]
async fn a_missing_base_commit_is_unavailable_not_replayed() {
    let (w, ids) = set_of(&["one"]).await;
    let gone = w.run(&ids[0]).base.unwrap().sha;
    // The repository is made again: the recorded commit is not in it.
    std::fs::remove_dir_all(w.project.join(".git")).unwrap();
    std::fs::remove_dir_all(w.project.join(".kagent")).unwrap();
    std::fs::write(w.project.join("fresh.txt"), "fresh\n").unwrap();
    for args in [&["init", "-q"][..], &["config", "user.email", "o@example.test"], &["config", "user.name", "Owner"], &["add", "fresh.txt"], &["commit", "-q", "-m", "another history"]] {
        git(&w.project, args);
    }
    let runs = w.engine.list(None).len();
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    assert_eq!((done.items[0].state, done.items[0].replay.clone()), (ItemState::Unavailable, None));
    assert!(done.items[0].why.contains(&gone) && done.items[0].why.contains("not replayed from another one"), "{}", done.items[0].why);
    assert_eq!(w.engine.list(None).len(), runs);
}

#[tokio::test]
async fn unapproved_checks_wait_for_the_owner() {
    let w = repo().await;
    let store = kagent_core::workflow::checks::ApprovalStore::new(w.dir.path().join("config/check-approvals.json"));
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    store.set_policy(&project, kagent_core::workflow::checks::SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.engine.set_approvals(Arc::new(store));
    w.defs.lock().unwrap().insert("iso".into(), format!("{}checks:\n  - name: ok\n    argv: [/bin/true]\n", super::worktree::ISO));
    w.model.script("Plan: one", vec![plan(&[("T1", &[], &[])])]);
    script_replay(&w, say(REPORT));
    let id = w.start("iso", "one").await.id;
    w.until_state(&id, RunState::AwaitingChecks).await;
    super::checks::approve(&w, &id);
    w.until_state(&id, RunState::Done).await;
    w.engine.create_set("s", std::slice::from_ref(&id), "").unwrap();
    disk(&w, 500);
    // The approval is taken back: a new store knows nothing of it.
    let fresh = kagent_core::workflow::checks::ApprovalStore::new(w.dir.path().join("config/fresh-approvals.json"));
    fresh.set_policy(&project, kagent_core::workflow::checks::SandboxMode::Unsandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.engine.set_approvals(Arc::new(fresh));
    let runs = w.engine.list(None).len();
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_eq!((b.state, b.pending_checks.len(), w.engine.list(None).len()), (BacktestState::AwaitingChecks, 1, runs));
    assert!(w.engine.continue_backtest(&b.id).await.is_err(), "Continue is no approval");
    assert!(w.engine.approve_backtest_checks(&b.id, &["0".into()]).await.is_err());
    script_replay(&w, say(REPORT));
    let hashes: Vec<String> = b.pending_checks.iter().map(|p| p.hash.clone()).collect();
    w.engine.approve_backtest_checks(&b.id, &hashes).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    assert_eq!(w.run(done.items[0].replay.as_ref().unwrap()).state, RunState::Done);
}

#[tokio::test]
async fn a_full_daemon_keeps_the_item_queued_until_a_slot_is_free() {
    let (w, _) = set_of(&["one"]).await;
    w.engine.set_config(EngineConfig { max_runs: 1, ..w.engine.config() });
    let hold = Arc::new(Notify::new());
    w.model.script("Implement T1: flat", vec![gate(&hold, "done")]);
    w.model.script("Review T1: flat", vec![pass()]);
    let other = w.start("implement-review", "flat").await.id;
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_eq!((b.state, b.items[0].state), (BacktestState::Running, ItemState::Queued), "workflows.maxRuns counts replays");
    script_replay(&w, say(REPORT));
    hold.notify_one();
    w.until_state(&other, RunState::Done).await;
    until_state(&w, &b.id, BacktestState::Done).await;
}

#[tokio::test]
async fn facts_stand_side_by_side_and_the_scorecard_leaves_replays_out() {
    let (w, ids) = set_of(&["one"]).await;
    let sc = Arc::new(kagent_core::workflow::scorecard::Scorecard::new(w.dir.path().join("scorecard.jsonl")));
    w.engine.set_scorecard(sc.clone());
    let hold = Arc::new(Notify::new());
    script_replay(&w, gate(&hold, REPORT));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    // While it runs, the replay has no number at all: not a zero.
    let facts = w.engine.backtest_facts(&w.engine.backtest(&b.id).unwrap());
    assert!(facts.lines.iter().all(|l| l.after.outcome.is_none() && l.after.rounds.is_none() && l.after.seconds.is_none()), "{facts:?}");
    assert!(facts.totals.iter().all(|t| t.pairs == 0 && t.before.is_none() && t.after.is_none() && t.too_few), "{facts:?}");
    hold.notify_one();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    let facts = w.engine.backtest_facts(&done);
    let roles: Vec<(&str, &str)> = facts.lines.iter().map(|l| (l.task.as_str(), l.role.as_str())).collect();
    assert_eq!(roles, [("T1", "implementer"), ("T1", "reviewer")], "no planner ran in the replay");
    assert_eq!((facts.lines[0].source.as_str(), facts.lines[0].after.outcome.as_deref(), facts.lines[0].after.rounds), (ids[0].as_str(), Some("done"), Some(1)));
    let (rows, _) = sc.snapshot();
    assert!(rows.iter().all(|r| r.backtest && r.role != "planner") && rows.len() == 2, "{rows:?}");
    let filter = kagent_core::workflow::scorecard::Filter::default();
    assert!(kagent_core::workflow::scorecard::groups(&rows, &filter, 0).is_empty(), "left out unless asked for");
    let asked = kagent_core::workflow::scorecard::Filter { backtests: true, ..filter };
    assert_eq!(kagent_core::workflow::scorecard::groups(&rows, &asked, 0).len(), 2);
}

#[tokio::test]
async fn after_a_restart_a_backtest_waits_for_continue() {
    let (w, _) = set_of(&["one"]).await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold, say(REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    // Asked, not only started: the held step is taken by this worker, not by the one that continues.
    w.until_asked(&replay, "Implement T1: Title T1", 2, 1).await;
    let second = super::restart::restarted(&w);
    second.set_disk(Arc::new(Free(Mutex::new(Some(500 * GIB)))));
    let read = second.backtest(&b.id).unwrap();
    assert_eq!((read.state, second.get(&replay).unwrap().state), (BacktestState::Halted, RunState::Paused));
    // The old engine is gone in a real restart: its backtest and its run are stopped here.
    w.engine.stop_backtest(&b.id).await.unwrap();
    until(10, "the old worker is cancelled", || w.running_workers(&replay) == 0).await;
    second.continue_backtest(&b.id).await.unwrap();
    until_said(10, || format!("{:?}", second.backtest(&b.id)), || second.backtest(&b.id).is_some_and(|b| b.state == BacktestState::Done)).await;
}

#[tokio::test]
async fn the_estimate_of_a_comparison_does_not_count_replays() {
    let (w, _) = set_of(&["one"]).await;
    let sc = Arc::new(kagent_core::workflow::scorecard::Scorecard::new(w.dir.path().join("scorecard.jsonl")));
    w.engine.set_scorecard(sc.clone());
    script_replay(&w, with_usage(say(REPORT), 1000, 100, None));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    until_state(&w, &b.id, BacktestState::Done).await;
    assert!(sc.snapshot().0.iter().any(|r| r.model == OTHER && r.input_tokens.is_some()), "the replay's row is one an estimate could use");
    let worker = |model: &str| WorkerSpec { kind: Kind::Subagent, profile: "implementer".into(), model: Some(model.into()) };
    let estimate = w.engine.estimate_comparison("implement-review", &[worker(OTHER), worker("ollama::third")], &|_| Billing::Free).unwrap();
    let used: Vec<u32> = estimate.candidates.iter().flat_map(|c| c.parts.iter().map(|p| p.runs)).collect();
    assert!(used.iter().all(|n| *n == 0), "{estimate:?}");
}
