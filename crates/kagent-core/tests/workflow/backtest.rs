//! A replay and a backtest (workflows.md section 32): temporary repositories, the scripted model, a fake figure of free space.

use std::path::Path;
use std::sync::{Arc, Mutex};

use kagent_core::workflow::backtest::{Backtest, BacktestRequest, BacktestState, DiskFree, ItemState, RoleNames, Variant, GIB};
use kagent_core::workflow::budget::Limits;
use kagent_core::workflow::evalset::SetRun;
use kagent_core::workflow::{EngineConfig, EngineError, Run, RunState};
use tokio::sync::Notify;

use super::evalset::{finished, repo};
use super::rig::*;
use super::worktree::{git, REPORT};

pub const OTHER: &str = "ollama::other-model";

pub fn roles(implementer: Option<&str>, reviewer: Option<&str>) -> RoleNames {
    RoleNames { implementer: implementer.map(Into::into), reviewer: reviewer.map(Into::into), planner: None }
}

/// Another model for the implementer.
pub fn other_model() -> Variant {
    Variant { models: roles(Some(OTHER), None), ..Default::default() }
}

pub fn budget() -> Limits {
    Limits { requests: Some(40), ..Default::default() }
}

/// Scripts the workers of one replay of a `finished` run (no planner runs).
pub fn script_replay(w: &Wf, step: Step) {
    w.model.script("Implement T1: Title T1", vec![step]);
    w.model.script("Review T1: Title T1", vec![pass()]);
}

async fn replayed(w: &Wf, row: &SetRun, variant: &Variant) -> Run {
    let run = w.engine.replay(row, variant, &budget(), "bt_0000000a", true).await.unwrap();
    w.until_state(&run.id, RunState::Done).await
}

fn newer_commit(w: &Wf) -> String {
    std::fs::write(w.project.join("later.txt"), "later\n").unwrap();
    git(&w.project, &["add", "later.txt"]);
    git(&w.project, &["commit", "-q", "-m", "later"]);
    git(&w.project, &["rev-parse", "HEAD"])
}

#[tokio::test]
async fn a_replay_starts_from_the_recorded_base_not_from_head() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let head = newer_commit(&w);
    assert_ne!(head, row.base);
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &other_model()).await;
    let tree = run.tasks[0].worktree.clone().expect("a worktree");
    assert_eq!((run.base.as_ref().map(|b| b.sha.clone()), tree.base_sha.clone()), (Some(row.base.clone()), row.base.clone()));
    assert_eq!(git(Path::new(&tree.path), &["rev-parse", "HEAD"]), row.base, "the worktree is of the recorded commit");
    assert!(!Path::new(&tree.path).join("later.txt").exists());
}

#[tokio::test]
async fn a_replay_uses_the_recorded_plan_and_runs_no_planner() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let planners = w.model.of("Plan: one").len();
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &other_model()).await;
    let old = w.run(&source);
    assert_eq!(w.model.of("Plan: one").len(), planners, "no planner ran");
    assert_eq!(run.planner_session, None);
    let tasks = |r: &Run| r.tasks.iter().map(|t| (t.id.clone(), t.title.clone(), t.description.clone(), t.done_when.clone(), t.class)).collect::<Vec<_>>();
    assert_eq!(tasks(&run), tasks(&old));
    assert_eq!((run.plan_summary.as_str(), run.goal.as_str(), run.protected.clone()), ("the summary", "one", old.protected.clone()));
    let tag = run.backtest.clone().expect("tagged");
    assert_eq!((tag.id.as_str(), tag.source), ("bt_0000000a", source));
    assert_eq!(run.definition.budget.run, budget().or(old.definition.budget.run), "the backtest's budget holds for the replay");
    assert!(run.origin_session.is_none() && run.ticket.is_none() && run.schedule.is_none() && !run.desk);
}

#[tokio::test]
async fn the_variant_changes_only_the_named_role() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let before = w.model.of("Implement T1: Title T1").len();
    let reviewers = w.model.of("Review T1: Title T1").len();
    let was = w.model.of("Review T1: Title T1")[0].model.clone();
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &other_model()).await;
    assert_eq!(w.model.of("Implement T1: Title T1")[before].model, OTHER);
    assert_eq!(w.model.of("Review T1: Title T1")[reviewers].model, was, "the reviewer is as recorded");
    let (new, old) = (run.pins.clone().unwrap(), w.run(&source).pins.unwrap());
    let model = |p: &kagent_core::workflow::pins::Pins, who: &str| p.models.iter().find(|m| m.who == who).map(|m| m.model.clone());
    assert_eq!(model(&new, "implementer").as_deref(), Some(OTHER));
    for who in ["planner", "reviewer"] {
        assert_eq!(model(&new, who), model(&old, who), "{who}");
    }
    assert_eq!(new.profiles, old.profiles);
    // A profile variant changes that role's worker only.
    script_replay(&w, say(REPORT));
    let run = replayed(&w, &row, &Variant { profiles: roles(Some("custom-b"), None), ..Default::default() }).await;
    assert_eq!(w.model.of("Implement T1: Title T1").last().unwrap().model, "ownprov::custom-b-own");
    let worker = |r: &Run, step: &str| r.definition.steps.iter().find(|s| s.id == step).unwrap().worker.clone().unwrap().profile;
    assert_eq!((worker(&run, "build").as_str(), worker(&run, "review").as_str()), ("custom-b", "reviewer"));
}

#[tokio::test]
async fn a_planner_variant_is_refused() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    let runs = w.engine.list(None).len();
    let try_it = |v: Variant| {
        let (engine, row) = (w.engine.clone(), row.clone());
        async move { engine.replay(&row, &v, &budget(), "bt_0000000a", true).await.unwrap_err().to_string() }
    };
    let planner = Variant { models: RoleNames { planner: Some(OTHER.into()), ..roles(Some(OTHER), None) }, ..Default::default() };
    assert!(try_it(planner).await.contains("cannot change the planner"));
    assert!(try_it(Variant::default()).await.contains("changes nothing"));
    assert!(try_it(Variant { profiles: roles(None, Some("nobody")), ..Default::default() }).await.contains("no profile 'nobody'"));
    assert_eq!(w.engine.list(None).len(), runs, "nothing started");
}

#[tokio::test]
async fn a_missing_base_commit_is_refused_and_starts_nothing() {
    let w = repo().await;
    let first = git(&w.project, &["rev-parse", "HEAD"]);
    newer_commit(&w);
    let source = finished(&w, "one").await;
    let row = w.engine.can_join(&source).unwrap();
    assert_ne!(row.base, first);
    // The recorded commit is gone: the branches that held it are removed and the repository is pruned.
    for t in w.engine.cleanup_worktrees(&source).await.unwrap() {
        assert!(t.removed, "{t:?}");
    }
    git(&w.project, &["reset", "-q", "--hard", &first]);
    for branch in git(&w.project, &["for-each-ref", "--format=%(refname:short)", "refs/heads/kagent"]).lines() {
        git(&w.project, &["branch", "-q", "-D", branch]);
    }
    git(&w.project, &["reflog", "expire", "--expire=now", "--all"]);
    git(&w.project, &["gc", "-q", "--prune=now"]);
    let runs = w.engine.list(None).len();
    let why = w.engine.replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.unwrap_err().to_string();
    assert_eq!(why, format!("the recorded base commit {} is not in the repository any more: it is not replayed from another one", row.base));
    assert_eq!(w.engine.list(None).len(), runs);
}

#[tokio::test]
async fn rerun_today_starts_from_head() {
    let w = repo().await;
    let source = finished(&w, "one").await;
    let head = newer_commit(&w);
    let hold = Arc::new(Notify::new());
    w.model.script("Plan: one", vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![gate(&hold, REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let run = w.engine.rerun(&source, true).await.unwrap();
    until(10, "the worktree", || w.run(&run.id).base.is_some()).await;
    assert_eq!(w.run(&run.id).base.unwrap().sha, head, "a re-run plans and works on today's code (28.2)");
    hold.notify_one();
    w.until_state(&run.id, RunState::Done).await;
}

/// A figure of free space the test sets: nothing is filled.
pub struct Free(pub Mutex<Option<u64>>);

impl DiskFree for Free {
    fn free_bytes(&self, _path: &Path) -> Option<u64> {
        *self.0.lock().unwrap()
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
async fn a_full_daemon_keeps_the_item_queued_and_a_restart_waits_for_continue() {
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
