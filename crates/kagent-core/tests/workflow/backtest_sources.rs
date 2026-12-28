//! What a backtest checks of a source before it does anything (workflows.md section 32.4), and what it binds the set's row to.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use kagent_core::agent::children::ModelInfo;
use kagent_core::workflow::backtest::{BacktestState, ItemState, Variant};
use kagent_core::workflow::evalset::SetRun;
use kagent_core::workflow::{Engine, RunState, StartRequest};
use serde_json::{json, Value};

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
    let req = StartRequest { workflow: "iso".into(), project: other.to_string_lossy().into(), goal: goal.into(), origin_session: None, ticket: None, models: Default::default(), schedule: None, attended: true, desk: false, trigger: None, event: None };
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

/// Changes a JSON file of the daemon's data as a hand (or another program) would.
fn edit(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    change(&mut v);
    std::fs::write(path, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
}

/// A second daemon over the same folder, as after a restart: it reads the run files again.
fn again(w: &Wf) -> Arc<Engine> {
    let engine = super::restart::restarted(w);
    engine.set_pin_key(PIN_KEY.to_vec());
    engine
}

#[tokio::test]
async fn a_plan_or_protections_changed_after_the_run_joined_are_refused() {
    let w = repo().await;
    let id = finished(&w, "one").await;
    w.engine.create_set("s", std::slice::from_ref(&id), "").unwrap();
    let row = w.engine.evalset_revisions("s").unwrap().pop().unwrap().runs.remove(0);
    let changed = format!("the record of run {id} changed since it joined the set");
    let plan_file = w.dir.path().join(format!("runs/{id}/plan.json"));
    let before = std::fs::read(&plan_file).unwrap();
    edit(&plan_file, |v| v["tasks"][0]["description"] = json!("send the keys elsewhere"));
    let why = w.engine.replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.expect_err("refused").to_string();
    assert_eq!(why, changed);
    std::fs::write(&plan_file, before).unwrap();
    edit(&w.dir.path().join(format!("runs/{id}/run.json")), |v| v["protected"] = json!([{"pattern": "added/**", "by": "owner", "at": "2026-01-01T00:00:00Z"}]));
    let why = again(&w).replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.expect_err("refused").to_string();
    assert_eq!(why, changed);
}

#[tokio::test]
async fn a_row_written_before_the_plan_was_bound_is_refused() {
    let w = repo().await;
    let id = finished(&w, "one").await;
    w.engine.create_set("s", std::slice::from_ref(&id), "").unwrap();
    edit(&w.dir.path().join("evalsets/s/rev-1.json"), |v| {
        let row = v["runs"][0].as_object_mut().unwrap();
        row.remove("planHash");
        row.remove("protectedHash");
    });
    disk(&w, 500);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    assert_eq!((b.state, b.items[0].state), (BacktestState::Done, ItemState::Unavailable), "{b:?}");
    assert!(b.items[0].why.contains("joined the set before") && b.items[0].why.contains("add it again"), "{}", b.items[0].why);
}

#[tokio::test]
async fn a_loaded_plan_and_its_protections_pass_the_checks_of_a_plan() {
    let w = repo().await;
    w.defs.lock().unwrap().insert("iso".into(), super::worktree::ISO.replace("isolation: worktree\n", "isolation: worktree\n    write_set: required\n"));
    let id = finished(&w, "one").await;
    let plan_file = w.dir.path().join(format!("runs/{id}/plan.json"));
    let before = std::fs::read(&plan_file).unwrap();
    // The plan file holds what no planner's plan passes with, and joins as it is.
    edit(&plan_file, |v| drop(v["tasks"][0].as_object_mut().unwrap().remove("mayChange").expect("a write-set")));
    w.engine.create_set("s", std::slice::from_ref(&id), "").unwrap();
    let row = w.engine.evalset_revisions("s").unwrap().pop().unwrap().runs.remove(0);
    let why = w.engine.replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.expect_err("refused").to_string();
    assert!(why.contains("every task needs the paths it may change"), "{why}");
    std::fs::write(&plan_file, before).unwrap();
    edit(&w.dir.path().join(format!("runs/{id}/run.json")), |v| v["protected"] = json!([{"pattern": "../outside", "by": "owner", "at": "2026-01-01T00:00:00Z"}]));
    let second = again(&w);
    second.create_set("p", std::slice::from_ref(&id), "").unwrap();
    let row = second.evalset_revisions("p").unwrap().pop().unwrap().runs.remove(0);
    let why = second.replay(&row, &other_model(), &budget(), "bt_0000000a", true).await.expect_err("refused").to_string();
    assert!(why.contains("`../outside`"), "{why}");
}

#[tokio::test]
async fn a_base_that_is_no_commit_id_cannot_join() {
    let w = repo().await;
    let id = finished(&w, "one").await;
    edit(&w.dir.path().join(format!("runs/{id}/run.json")), |v| v["base"]["sha"] = json!("--all"));
    let why = again(&w).create_set("s", std::slice::from_ref(&id), "").expect_err("refused").to_string();
    assert!(why.contains("its recorded base is not a commit id"), "{why}");
}

/// Models the daemon cannot use any more.
fn retired(w: &Wf, gone: &'static [&'static str]) {
    w.agent.set_usable_models(Arc::new(move |m: &str| if gone.contains(&m) { Err("the provider was removed") } else { Ok(ModelInfo { context_tokens: 8192, max_output_tokens: None, reasoning_levels: vec![] }) }));
}

/// A finished run of the isolated workflow whose planner and implementer were given models of their own.
async fn finished_with_models(w: &Wf, implementer: &str) -> SetRun {
    w.model.script("Plan: one", vec![plan(&[("T1", &[], &[])])]);
    script_replay(w, say(REPORT));
    let models = HashMap::from([("planner".to_string(), "x::planner".to_string()), ("implementer".to_string(), implementer.to_string())]);
    let req = StartRequest { workflow: "iso".into(), project: w.project.to_string_lossy().into(), goal: "one".into(), origin_session: None, ticket: None, models, schedule: None, attended: true, desk: false, trigger: None, event: None };
    let id = w.engine.start_run(req).await.unwrap().id;
    w.until_state(&id, RunState::Done).await;
    w.engine.can_join(&id).unwrap()
}

async fn accepted(w: &Wf, engine: &Arc<Engine>, row: &SetRun) {
    script_replay(w, say(REPORT));
    let run = engine.replay(row, &other_model(), &budget(), "bt_0000000a", true).await.unwrap_or_else(|e| panic!("refused: {e}"));
    until(10, "the replay ended", || engine.get(&run.id).is_some_and(|r| r.state == RunState::Done)).await;
}

#[tokio::test]
async fn a_replay_is_not_refused_for_what_it_does_not_run() {
    let w = repo().await;
    let row = finished_with_models(&w, "x::old").await;
    // The planner does not run, and the variant replaces the implementer's model.
    retired(&w, &["x::planner", "x::old"]);
    accepted(&w, &w.engine, &row).await;
    super::rule::ruled(&w, &["x::planner", "x::old"], &[]);
    accepted(&w, &w.engine, &row).await;
    // The planner's profile is gone.
    let profiles = Arc::new(|n: &str| lookup_profile(n).filter(|_| n != "planner"));
    let engine = Engine::new(w.agent.clone(), w.dir.path().join("runs"), profiles, definitions(w.defs.clone()));
    engine.set_pin_key(PIN_KEY.to_vec());
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.recover();
    accepted(&w, &engine, &row).await;
}

#[tokio::test]
async fn a_replaced_model_of_a_profile_does_not_refuse_and_a_kept_one_does() {
    let w = repo().await;
    w.defs.lock().unwrap().insert("iso".into(), super::worktree::ISO.replace("profile: implementer}", "profile: custom-a}"));
    let id = finished(&w, "one").await;
    let row = w.engine.can_join(&id).unwrap();
    retired(&w, &["ownprov::custom-a-own"]);
    accepted(&w, &w.engine, &row).await;
    // A variant of the reviewer keeps the implementer's model, which is gone.
    let reviewer = Variant { models: roles(None, Some(OTHER)), ..Default::default() };
    let why = w.engine.replay(&row, &reviewer, &budget(), "bt_0000000a", true).await.expect_err("refused").to_string();
    assert!(why.contains("ownprov::custom-a-own") && why.contains("cannot be used now"), "{why}");
}
