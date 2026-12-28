//! What a replay drops and what stops a backtest (workflows.md sections 32.4 and 32.5): the push and pull request steps, the plan gate,
//! a source that changed, a paired device that is revoked.

use std::sync::{Arc, Mutex};

use kagent_core::audit::remote::{scope, RemoteOrigin, REVOKED};
use kagent_core::workflow::backtest::{BacktestState, ItemState, GIB};
use kagent_core::workflow::push_names::PushPolicy;
use kagent_core::workflow::{Engine, EngineConfig, EngineError, Run, RunState};
use serde_json::{json, Value};

use super::backtest::*;
use super::backtest_run::*;
use super::evalset::{finished, repo};
use super::rig::*;
use super::worktree::{git, ISO, REPORT};

fn sends_nothing(run: &Run) {
    let definition = serde_json::to_string(&run.definition).unwrap();
    assert!(!definition.contains("\"push\"") && !definition.contains("pull_request"), "{definition}");
    assert!(run.pushes.is_empty() && run.push_address.is_none(), "{:?}", run.pushes);
}

/// A finished run of a workflow with a push step and a pull request step, in a set. Nothing is pushed: its card waits.
async fn pushing_source(w: &Wf) {
    let def = ISO.replace("  - id: wrap\n", "  - id: push\n    role: orchestrator\n    do: push\n  - id: pr\n    role: orchestrator\n    do: pull_request\n  - id: wrap\n");
    w.defs.lock().unwrap().insert("iso".into(), def);
    git(&w.project, &["remote", "add", "origin", "https://forge.example/o/r.git"]);
    w.engine.set_config(EngineConfig { push: PushPolicy { enabled: true, ..Default::default() }, ..w.engine.config() });
    let id = finished(w, "one").await;
    let source = w.run(&id);
    assert!(source.push_address.is_some(), "the source has a push step");
    w.engine.create_set("s", &[id], "").unwrap();
    disk(w, 500);
}

#[tokio::test]
async fn a_replay_of_a_run_that_pushes_has_no_push_and_no_pull_request_step() {
    let w = repo().await;
    pushing_source(&w).await;
    script_replay(&w, say(REPORT));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    let replay = w.run(done.items[0].replay.as_ref().unwrap());
    assert_eq!(replay.state, RunState::Done, "{}", replay.reason);
    sends_nothing(&replay);
}

#[tokio::test]
async fn a_replay_still_has_no_push_step_after_a_restart_and_continue() {
    let w = repo().await;
    pushing_source(&w).await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold, say(REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let b = w.engine.start_backtest(request(false)).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    // Asked, not only started: the held step is taken by this worker, not by the one that continues.
    w.until_asked(&replay, "Implement T1: Title T1", 2, 1).await;
    let second = again(&w);
    second.set_config(EngineConfig { push: PushPolicy { enabled: true, ..Default::default() }, ..second.config() });
    w.engine.stop_backtest(&b.id).await.unwrap();
    until(10, "the old worker is cancelled", || w.running_workers(&replay) == 0).await;
    second.continue_backtest(&b.id).await.unwrap();
    until_said(10, || format!("{:?}", second.backtest(&b.id)), || second.backtest(&b.id).is_some_and(|b| b.state == BacktestState::Done)).await;
    let run = second.get(&replay).unwrap();
    assert_eq!(run.state, RunState::Done, "{}", run.reason);
    sends_nothing(&run);
}

fn again(w: &Wf) -> Arc<Engine> {
    let engine = super::restart::restarted(w);
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.set_disk(Arc::new(Free(Mutex::new(Some(500 * GIB)))));
    engine
}

/// One hand's edit of a run file.
type Change = Box<dyn Fn(&mut Value)>;

#[tokio::test]
async fn a_source_whose_definition_goal_base_or_signature_changed_is_unavailable() {
    let w = repo().await;
    let id = finished(&w, "one").await;
    w.engine.create_set("s", std::slice::from_ref(&id), "").unwrap();
    let file = w.dir.path().join(format!("runs/{id}/run.json"));
    let before = std::fs::read(&file).unwrap();
    let other = "0".repeat(40);
    let changes: [(&str, Change); 4] = [
        ("definition", Box::new(|v| v["definition"]["description"] = json!("another"))),
        ("goal", Box::new(|v| v["goal"] = json!("another goal"))),
        ("base", Box::new(move |v| v["base"]["sha"] = json!(other))),
        ("signature", Box::new(|v| v["pins"]["mac"] = json!("0".repeat(64)))),
    ];
    for (what, change) in changes {
        let mut run: Value = serde_json::from_slice(&before).unwrap();
        change(&mut run);
        std::fs::write(&file, serde_json::to_vec(&run).unwrap()).unwrap();
        let engine = again(&w);
        let b = engine.start_backtest(request(true)).await.unwrap();
        assert_eq!((b.state, b.items[0].state, b.items[0].replay.clone()), (BacktestState::Done, ItemState::Unavailable, None), "{what}: {b:?}");
        let why = &b.items[0].why;
        assert!(why.contains("cannot be trusted") || why.contains("changed since it joined"), "{what}: {why}");
    }
}

#[tokio::test]
async fn a_source_with_a_plan_gate_replays_without_the_gate() {
    let w = repo().await;
    w.defs.lock().unwrap().insert("iso".into(), ISO.replace("profile: planner}\n", "profile: planner}\n    gate: owner\n"));
    w.model.script("Plan: one", vec![plan(&[("T1", &[], &[])])]);
    script_replay(&w, say(REPORT));
    let id = w.start("iso", "one").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_state(&id, RunState::Done).await;
    w.engine.create_set("s", &[id], "").unwrap();
    disk(&w, 500);
    let asked = |w: &Wf| w.notices().iter().filter(|n| n.contains("the plan is ready")).count();
    let before = asked(&w);
    script_replay(&w, say(REPORT));
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    assert_eq!((w.run(done.items[0].replay.as_ref().unwrap()).state, asked(&w)), (RunState::Done, before));
}

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() }
}

fn of_the_phone(by: Option<&RemoteOrigin>) -> bool {
    by.is_some_and(|by| by.device == "d_a")
}

#[tokio::test]
async fn revoking_the_phone_stops_its_backtest_and_the_replay() {
    let (w, _) = set_of(&["one", "two"]).await;
    w.model.script("Implement T1: Title T1", vec![Step::Hold]);
    let a = phone();
    let b = scope(Some(a.clone()), w.engine.start_backtest(request(true))).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    until(10, "the replay's worker", || w.running_workers(&replay) == 1).await;
    a.stay.end();
    assert_eq!(w.engine.stop_started_by(&of_the_phone).await, 1, "a backtest is counted once, with its replay");
    let b = w.engine.backtest(&b.id).unwrap();
    assert_eq!((b.state, b.reason.as_str(), w.run(&replay).state, b.items[1].state), (BacktestState::Stopped, REVOKED, RunState::Stopped, ItemState::Stopped));
    // One that is started as the phone goes out does not stay, and nothing of it runs.
    let runs = w.engine.list(None).len();
    let late = scope(Some(a), w.engine.start_backtest(request(true))).await;
    assert!(matches!(&late, Err(EngineError::Conflict(why)) if why == REVOKED), "{late:?}");
    assert!(w.engine.list_backtests().iter().all(|b| b.state == BacktestState::Stopped));
    assert_eq!(w.engine.list(None).len(), runs);
}
