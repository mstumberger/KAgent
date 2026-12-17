//! H4 (workflows.md section 17.6): what the owner decides about a task that waits at a budget: Raise, Continue with another model, Stop.
//! Nothing else moves it: no tool of the run's workers or of the Brain does.

use std::time::Duration;

use kagent_core::workflow::budget::{Limits, Scope};
use kagent_core::workflow::{report, Decision, EngineConfig, EngineError, RunState, TaskState};

use super::budget::text;
use super::coder::{coded, Play};
use super::rig::*;

const TASK: &str = "Implement T1: build the thing";

async fn parked_at_two(extra_imp: &str) -> (Wf, String) {
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("capped".into(), text("capped", "budget:\n  task: {requests: 2}\n", false, extra_imp, 1));
    w.model.script(TASK, vec![call("probe_a"), call("probe_a"), say("done after the raise")]);
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("capped", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    (w, id)
}

fn limits(requests: u64) -> Limits {
    Limits { requests: Some(requests), ..Default::default() }
}

fn refused(e: EngineError) -> String {
    e.to_string()
}

#[tokio::test]
async fn raise_stores_the_new_limit_on_the_run_and_the_same_worker_goes_on() {
    let (w, id) = parked_at_two("").await;
    // What is refused: nothing set, not above what is used, not above the limit, the wrong scope, an unknown task.
    assert!(refused(w.engine.raise_budget(&id, "T1", Scope::Task, Limits::default()).unwrap_err()).contains("set at least one"));
    assert!(refused(w.engine.raise_budget(&id, "T1", Scope::Task, limits(2)).unwrap_err()).contains("is not above what is used (2)"));
    assert!(refused(w.engine.raise_budget(&id, "T1", Scope::Task, Limits { minutes: Some(0), ..Default::default() }).unwrap_err()).contains("budget.minutes: 1 to 100000, not 0"));
    assert!(refused(w.engine.raise_budget(&id, "T1", Scope::Run, limits(9)).unwrap_err()).contains("stopped at its own budget: raise the task's budget"));
    assert!(matches!(w.engine.raise_budget(&id, "T9", Scope::Task, limits(9)), Err(EngineError::NotFound(_))));
    assert_eq!(w.run(&id).raised.tasks.len(), 0, "nothing was stored by a refusal");
    let before = w.model.of(TASK).len();

    let run = w.engine.raise_budget(&id, "T1", Scope::Task, limits(4)).unwrap();
    assert_eq!(run.raised.tasks.get("T1").and_then(|l| l.requests), Some(4));
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!(run.definition.budget.task.requests, Some(2), "the definition is not written back");
    assert_eq!((run.tasks[0].state, run.tasks[0].usage.requests), (TaskState::Done, Some(4)), "two before, the implementer's third and the reviewer's");
    // The same worker session was told, in its own words, and went on with its context.
    let seen = w.model.of(TASK);
    assert_eq!(seen.len(), before + 1);
    assert_eq!(seen.last().unwrap().users.last().unwrap(), "The owner raised your budget. Continue the task you were working on.");
    assert_eq!(w.workers(&id).iter().filter(|c| c.title.starts_with("Implement T1")).count(), 1, "the same session");
    assert_eq!((run.tasks[0].park.is_none(), run.tasks[0].parks, run.tasks[0].attempts.len()), (true, 0, 1));
}

#[tokio::test]
async fn raising_the_run_sends_every_task_parked_at_it_back_to_work() {
    let w = wf().await;
    w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..w.engine.config() });
    w.defs.lock().unwrap().insert("runcap".into(), text("runcap", "budget:\n  run: {requests: 3}\n", true, "", 2).replace("    worker: {kind: subagent, profile: planner}\n    gate: owner\n", "    worker: {kind: subagent, profile: planner}\n    gate: owner\n"));
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    // Both implementers are held until both have asked, so the run's three requests are taken by the planner and the two of them.
    let (r1, r2) = (std::sync::Arc::new(tokio::sync::Notify::new()), std::sync::Arc::new(tokio::sync::Notify::new()));
    w.model.script("Implement T1: Title T1", vec![gate(&r1, "T1 done")]);
    w.model.script("Implement T2: Title T2", vec![gate(&r2, "T2 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("runcap", "two").await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    until(10, "both implementers asked the model", || w.model.of("Implement T1: Title T1").len() == 1 && w.model.of("Implement T2: Title T2").len() == 1).await;
    r1.notify_one();
    r2.notify_one();
    w.until_state(&id, RunState::Parked).await;
    assert!(refused(w.engine.raise_budget(&id, "T1", Scope::Task, limits(9)).unwrap_err()).contains("stopped at the run's budget: raise the run's budget"));
    assert!(refused(w.engine.switch_model(&id, "T1", "other::model", limits(9)).unwrap_err()).contains("raise the run's budget first"));
    w.engine.raise_budget(&id, "T1", Scope::Run, limits(10)).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[1].state, run.raised.run.requests), (TaskState::Done, TaskState::Done, Some(10)));
}

#[tokio::test]
async fn another_model_is_a_new_attempt_that_records_it_and_needs_room_for_it() {
    let (w, id) = parked_at_two("").await;
    assert!(refused(w.engine.switch_model(&id, "T1", "nonsense", limits(6)).unwrap_err()).contains("is not a model ref"));
    let e = refused(w.engine.switch_model(&id, "T1", "other::model", Limits::default()).unwrap_err());
    assert!(e.contains("would be refused at its first request: raise the budget with it"), "{e}");
    w.model.script(TASK, vec![say("done with the other model")]);
    let first = w.session_of(&id, "T1", "implementer");
    let run = w.engine.switch_model(&id, "T1", "other::model", limits(6)).unwrap();
    assert_eq!(run.raised.tasks["T1"].requests, Some(6));
    let run = w.until_state(&id, RunState::Done).await;
    let t = &run.tasks[0];
    assert_eq!(t.attempts.len(), 2);
    assert_eq!((t.attempts[0].outcome.as_deref(), t.attempts[1].model.as_deref(), t.attempts[1].auto, t.attempts[1].outcome.as_deref()), (Some("budget"), Some("other::model"), false, Some("done")));
    assert_eq!(t.attempts[0].reason, "stopped at its budget: 2 of 2 requests, continued with other::model");
    assert_eq!(t.models.get("implementer").map(String::as_str), Some("other::model"));
    let seen = w.model.of(TASK);
    assert_eq!(seen.last().unwrap().model, "other::model", "the new worker's request was made with the model the owner picked");
    assert_ne!(w.session_of(&id, "T1", "implementer"), first, "a new worker: the old session is not resumed");
    assert_eq!(w.model.of("Review T1: build the thing").len(), 1);
}

#[tokio::test]
async fn another_model_cannot_make_a_review_by_the_same_model_and_a_coder_has_none_to_pick() {
    // The reviewer is the task's next worker; the implementer runs on a::b; a::b for the reviewer is refused.
    let w = wf().await;
    // (a reviewer of the same profile as the implementer, on another model: a review, section 2)
    let same = text("steps", "budget:\n  task: {requests: 1}\n", false, "    model: \"a::b\"\n    budget: {requests: 3}\n", 1).replace("{kind: subagent, profile: reviewer}", "{kind: subagent, profile: implementer}");
    w.defs.lock().unwrap().insert("steps".into(), same);
    w.model.script(TASK, vec![call("probe_a"), say("done")]);
    let id = w.start("steps", "build the thing").await.id;
    w.until_task(&id, "T1", TaskState::Parked).await;
    assert_eq!(w.task(&id, "T1").park.unwrap().stage, TaskState::InReview);
    let e = refused(w.engine.switch_model(&id, "T1", "a::b", limits(9)).unwrap_err());
    assert!(e.contains("a review by the same model is not a review"), "{e}");
    w.engine.switch_model(&id, "T1", "c::d", limits(9)).unwrap();
    assert_eq!(w.task(&id, "T1").models.get("reviewer").map(String::as_str), Some("c::d"));

    let (w, fake) = coded().await;
    w.defs.lock().unwrap().insert("coded".into(), super::coder::CODED.replace("description: d\n", "description: d\nbudget:\n  task: {requests: 1}\n"));
    fake.play(Play::Streaming(&[(1, None, None)]));
    let id = w.start("coded", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    let e = refused(w.engine.switch_model(&id, "T1", "other::model", limits(9)).unwrap_err());
    assert!(e.contains("is a coding agent: it uses the model of its profile"), "{e}");
}

#[tokio::test]
async fn stop_ends_the_task_or_the_run_and_the_report_says_where_it_stopped() {
    let (w, id) = parked_at_two("").await;
    let status = report::status(&w.run(&id));
    assert!(status.contains("budget: requests 2 of 2, tokens not limited, minutes not limited") && status.contains("waiting for the owner: budget: requests, used 2 of 2"), "{status}");
    let run = w.engine.stop_run(&id).await.unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.tasks[0].error.as_str()), (RunState::Stopped, TaskState::Stopped, "stopped at its budget: 2 of 2 requests"));
    // Nothing on the other choices once it is over.
    assert!(w.engine.raise_budget(&id, "T1", Scope::Task, limits(9)).is_err());
    let (w, id) = parked_at_two("").await;
    assert!(w.engine.decide(&id, "T1", Decision::Accept).unwrap_err().to_string().contains("raise it, pick another model, continue it or drop it"));
    w.engine.decide(&id, "T1", Decision::Drop).unwrap();
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.report.contains("stopped at its budget: 2 of 2 requests") && run.report.contains("budget: requests 2 of 2"), "{}", run.report);
}

#[tokio::test]
async fn a_worker_has_no_tool_that_changes_a_budget_a_model_or_a_hold() {
    let (w, _id) = parked_at_two("").await;
    let tools = &w.model.of(TASK)[0].tools;
    assert!(!tools.iter().any(|t| t.contains("budget") || t.contains("raise") || t.contains("model") || t.contains("continue") || t.starts_with("workflow_")), "{tools:?}");
    let mut reg = kagent_core::tool::ToolRegistry::new();
    w.waccess.register(&mut reg);
    let mut names: Vec<String> = reg.contracts().iter().map(|c| c.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["ask", "report_progress", "workflow_answer", "workflow_message", "workflow_run", "workflow_status", "workflow_stop"], "the Brain's tools over runs: none raises, switches or continues");
}
