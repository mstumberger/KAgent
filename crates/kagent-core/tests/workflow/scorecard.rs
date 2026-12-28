//! H5 (workflows.md section 18): the rows the engine writes when a run ends, from runs on the scripted model: a first-round pass, a task that
//! needed another round, a retried one, a task parked at a budget and stopped. Every number of the table is checked on hand-built runs in
//! `scorecard/tests.rs`; here the engine makes the run.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::workflow::scorecard::{groups, Filter, Scorecard};
use kagent_core::workflow::{Decision, EngineConfig, RunState, TaskState};

use super::budget::text;
use super::rig::*;

const PLAN: &str = "Plan: build the thing";
const REFUSED: &str = "error sending request for url (https://api.example.test): connection refused";

fn attach(w: &Wf) -> (Arc<Scorecard>, std::path::PathBuf) {
    let path = w.dir.path().join("data/scorecard.jsonl");
    let sc = Arc::new(Scorecard::new(&path));
    w.engine.set_scorecard(sc.clone());
    (sc, path)
}

async fn approved(w: &Wf, tasks: &[(&str, &[&str], &[&str])]) -> String {
    w.model.script(PLAN, vec![with_usage(plan(tasks), 500, 50, None)]);
    let id = w.start("plan-implement-review", "build the thing").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    id
}

#[tokio::test]
async fn a_finished_run_writes_one_row_per_task_and_role_that_survive_a_restart() {
    let w = wf().await;
    let (sc, path) = attach(&w);
    w.model.script("Implement T1: Title T1", vec![with_usage(say("changed a.rs"), 100, 20, None)]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    w.model.script("Implement T2: Title T2", vec![with_usage(say("first try"), 200, 40, None), with_usage(fixed("second try", "f1"), 210, 41, None)]);
    w.model.script("Review T2: Title T2", vec![with_usage(changes("fix it"), 60, 12, None), with_usage(pass(), 60, 12, None)]);
    let id = approved(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[])]).await;
    w.until_state(&id, RunState::Done).await;

    let (rows, dropped) = sc.snapshot();
    assert_eq!((rows.len(), dropped), (5, 0), "the planner, and the implementer and the reviewer of two tasks: {rows:?}");
    let row = |task: &str, role: &str| rows.iter().find(|r| r.task == task && r.role == role).unwrap();
    let (t1, t2, rev2, plan_row) = (row("T1", "implementer"), row("T2", "implementer"), row("T2", "reviewer"), row("", "planner"));
    assert_eq!((t1.first_pass, t1.rounds, t1.changes_received, t1.outcome.as_str(), t1.requests, t1.input_tokens), (true, 1, 0, "done", Some(1), Some(100)));
    assert_eq!((t2.first_pass, t2.rounds, t2.changes_received, t2.outcome.as_str(), t2.requests, t2.input_tokens), (false, 2, 1, "done", Some(2), Some(410)));
    assert_eq!((rev2.rounds, rev2.changes_received, rev2.passes_given, rev2.requests), (2, 1, 1, Some(2)));
    assert_eq!((plan_row.requests, plan_row.input_tokens, plan_row.planned, plan_row.planned_done, plan_row.rounds), (Some(1), Some(500), 2, 2, 1));
    assert_eq!((t1.worker.as_str(), t1.model.as_str(), rev2.worker.as_str()), ("subagent:implementer", "", "subagent:reviewer"));
    assert_eq!(rows.iter().map(|r| r.run.as_str()).collect::<std::collections::HashSet<_>>(), [id.as_str()].into(), "all of this run");
    // The file holds them, and a store over it after a restart reads the same rows; the groups come out of them.
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 5);
    let back = Scorecard::new(&path);
    assert_eq!(back.snapshot().0, rows);
    let g = groups(&rows, &Filter::default(), w.engine.now().timestamp());
    let imp = g.iter().find(|g| g.role == "implementer").unwrap();
    assert_eq!((imp.tasks, imp.too_few, imp.first_pass, imp.rounds, imp.changes_received, imp.requests), (2, true, 1, 3, 1, Some(3)));
    // `workflow_status` reads it as a table and cannot change it.
    let table = w.engine.scorecard_text(None, None);
    assert!(table.contains("implementer subagent:implementer (profile's model, routine): 2 tasks, too few to compare"), "{table}");
}

#[tokio::test]
async fn a_retried_task_a_parked_task_and_a_stopped_run_are_counted_as_they_happened() {
    let w = wf().await;
    let (sc, _) = attach(&w);
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", "budget:\n  task: {requests: 2}\n", true, "", 2));
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    // T1: an unreachable provider once (an automatic new attempt), then the work, which is refused at the budget after one more request.
    w.model.script("Implement T1: Title T1", vec![fail(REFUSED), call("probe_a"), call("probe_a"), say("never asked")]);
    w.model.script("Implement T2: Title T2", vec![say("T2 done")]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("capped", "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    w.until_task(&id, "T1", TaskState::Parked).await;
    w.until_task(&id, "T2", TaskState::Done).await;
    assert!(sc.snapshot().0.is_empty(), "a run that has not ended has no rows");
    w.engine.decide(&id, "T1", Decision::Drop).await.unwrap();
    w.until_state(&id, RunState::Done).await;

    let rows = sc.snapshot().0;
    let imp = rows.iter().find(|r| r.task == "T1" && r.role == "implementer").unwrap();
    assert_eq!((imp.outcome.as_str(), imp.attempts, imp.retries, imp.auto_retries, imp.budget_parks, imp.limit_parks, imp.stalls), ("dropped", 2, 1, 1, 1, 0, 0), "{imp:?}");
    let ok = rows.iter().find(|r| r.task == "T2" && r.role == "implementer").unwrap();
    assert_eq!((ok.outcome.as_str(), ok.first_pass, ok.attempts, ok.budget_parks), ("done", true, 1, 0));
    assert!(rows.iter().all(|r| r.task != "T1" || r.role != "reviewer"), "no reviewer ever saw T1");
}

#[tokio::test]
async fn a_run_that_is_stopped_leaves_rows_for_the_tasks_that_started_and_none_for_the_rest() {
    let w = wf().await;
    let (sc, _) = attach(&w);
    let release = Arc::new(tokio::sync::Notify::new());
    w.model.script("Implement T1: Title T1", vec![gate(&release, "never")]);
    let id = approved(&w, &[("T1", &[], &[]), ("T2", &["T1"], &[])]).await;
    w.until_asked(&id, "Implement T1: Title T1", 1, 1).await;
    w.engine.stop_run(&id).await.unwrap();
    w.until_state(&id, RunState::Stopped).await;
    until(10, "the rows are written", || sc.snapshot().0.iter().any(|r| r.task == "T1")).await;
    let rows = sc.snapshot().0;
    let t1 = rows.iter().find(|r| r.task == "T1" && r.role == "implementer").unwrap();
    assert_eq!((t1.outcome.as_str(), t1.attempts), ("stopped", 1));
    assert!(rows.iter().all(|r| r.task != "T2"), "T2 never started");
}

#[tokio::test]
async fn without_a_scorecard_nothing_is_written_and_the_tool_says_so() {
    let w = wf().await;
    w.model.script("Implement T1: Title T1", vec![say("changed a.rs")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let id = approved(&w, &[("T1", &[], &[])]).await;
    w.until_state(&id, RunState::Done).await;
    assert!(w.engine.scorecard_text(None, None).contains("no scorecard"));
}

#[tokio::test]
async fn the_backfill_of_old_runs_happens_once_and_the_owners_reset_is_not_undone() {
    let w = wf().await;
    w.model.script(PLAN, vec![with_usage(plan(&[("T1", &[], &[])]), 500, 50, None)]);
    w.model.script("Implement T1: Title T1", vec![with_usage(say("changed a.rs"), 100, 20, None)]);
    w.model.script("Review T1: Title T1", vec![with_usage(pass(), 50, 10, None)]);
    // The run ends before any scorecard is attached: the engine writes no row for it.
    let id = approved(&w, &[("T1", &[], &[])]).await;
    w.until_state(&id, RunState::Done).await;
    // The file of the run as an older version wrote it: no attempts, parks, models or automatic retries.
    let file = w.dir.path().join("runs").join(&id).join("run.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for t in v["tasks"].as_array_mut().unwrap() {
        for k in ["attempts", "parked", "models", "autoRetries"] {
            t.as_object_mut().unwrap().remove(k);
        }
    }
    std::fs::write(&file, serde_json::to_vec(&v).unwrap()).unwrap();
    let (sc, path) = attach(&w);
    assert_eq!(w.engine.backfill_scorecard(), 3, "the planner, the implementer and the reviewer");
    let (rows, _) = sc.snapshot();
    assert!(rows.iter().all(|r| r.backfilled && r.run == id));
    assert_eq!(rows.iter().find(|r| r.role == "implementer").unwrap().input_tokens, Some(100), "usage the run holds is counted");
    assert_eq!(w.engine.backfill_scorecard(), 0, "once");
    // The owner's Reset empties it; the next start does not bring the old rows back.
    assert_eq!(sc.reset(), 3);
    assert_eq!(w.engine.backfill_scorecard(), 0);
    assert!(Scorecard::new(&path).snapshot().0.is_empty());
}

/// A custom implementer that declares an answer shape.
fn with_contract(name: &str) -> Option<kagent_core::agent::children::Profile> {
    let output = serde_json::from_value(serde_json::json!({"format": "json", "fields": [{"name": "verdict_field", "pointer": "/verdict_field", "type": "integer"}]})).unwrap();
    lookup_profile(name).map(|p| if name == "custom-a" { kagent_core::agent::children::Profile { output: Some(output), ..p } } else { p })
}

#[tokio::test]
async fn no_contract_field_reaches_a_scorecard_row() {
    let mut w = wf().await;
    let engine = kagent_core::workflow::Engine::new(w.agent.clone(), w.dir.path().join("runs"), Arc::new(with_contract), definitions(w.defs.clone()));
    engine.set_differ(Arc::new(|_, files| format!("diff of {}", files.join(","))));
    engine.set_pin_key(PIN_KEY.to_vec());
    w.engine = engine;
    let (sc, path) = attach(&w);
    let def = text("shaped", "", false, "", 1).replace("profile: implementer", "profile: custom-a");
    assert!(def.contains("custom-a"), "{def}");
    w.defs.lock().unwrap().insert("shaped".into(), def);
    w.model.script("Implement T1: build the thing", vec![say("{\"verdict_field\": 987654}")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("shaped", "build the thing").await.id;
    w.until_state(&id, RunState::Done).await;
    let rows = sc.snapshot().0;
    assert!(rows.iter().any(|r| r.worker == "subagent:custom-a" && r.requests == Some(1)), "no retry for a worker: {rows:?}");
    let stored = std::fs::read_to_string(&path).unwrap();
    assert!(!stored.contains("verdict_field") && !stored.contains("987654"), "{stored}");
}
