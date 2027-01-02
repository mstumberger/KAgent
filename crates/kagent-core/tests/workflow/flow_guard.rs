//! What the engine enforces about a flow (flows.md sections 2.6 and 2.7): budgets, the limits, the runs it starts, and nobody there.

use std::time::Duration;

use kagent_core::workflow::budget::{Limits, Scope};
use kagent_core::workflow::flow::{AskKind, NodeState, CONTINUE};
use kagent_core::workflow::{EngineConfig, EngineError, RunState, TaskState};
use tokio_util::sync::CancellationToken;

use super::checks::{approve, script};
use super::flow_rig::*;
use super::rig::*;
use super::worktree::REPORT;

const END: &str = "id: done, kind: end, result: ok";
const START: &str = "id: start, kind: start";
const IMPL: &str = "Implement T1: build it";

fn one_worker(f: &Fl, head: &str) {
    f.put(head, &[START, &format!("id: a, kind: worker, {WORKER}, prompt: one"), END], &["from: start, to: a", "from: a, to: done"]);
}

/// start -> sub (the pipeline `chk`) -> done, or `bad` when it failed.
fn one_sub(f: &Fl, head: &str) {
    f.put(head, &[START, "id: sub, kind: workflow, workflow: chk, goal: \"{{input.goal}}\"", END, "id: bad, kind: end, result: failed"], &["from: start, to: sub", "from: sub, to: done", "from: sub, to: bad, on: failed"]);
}

fn sub_of(f: &Fl, id: &str) -> Option<kagent_core::workflow::Run> {
    f.w.engine.list(None).into_iter().find(|r| r.parent_run.as_deref() == Some(id))
}

async fn sub_started(f: &Fl, id: &str) -> kagent_core::workflow::Run {
    until(10, "the run of the node", || sub_of(f, id).is_some()).await;
    sub_of(f, id).unwrap()
}

#[tokio::test]
async fn a_worker_node_stops_at_the_budget_and_the_owner_raises_it() {
    let f = fl().await;
    f.w.engine.set_config(EngineConfig { park_chunk: Duration::from_millis(25), ..f.w.engine.config() });
    one_worker(&f, "budget:\n  task: {requests: 2}\n");
    f.w.model.script(&tag("a"), vec![call("probe_a"), call("probe_a"), say("done")]);
    let id = f.start().await.id;
    let run = f.w.until_state(&id, RunState::Parked).await;
    assert_eq!(f.w.model.of(&tag("a")).len(), 2, "the third request was not sent");
    assert_eq!(run.task("a").unwrap().park.as_ref().unwrap().reason, "budget: requests, used 2 of 2");
    assert!(run.waits_for_owner());
    assert!(f.w.engine.continue_run(&id).await.is_err(), "Continue alone raises nothing");
    f.w.engine.raise_budget(&id, "a", Scope::Task, Limits { requests: Some(9), ..Default::default() }).unwrap();
    f.w.until_state(&id, RunState::Done).await;
    assert_eq!(f.w.workers(&id).len(), 1, "the same worker went on");
}

#[tokio::test]
async fn with_the_runs_budget_spent_no_workflow_is_started() {
    let f = fl().await;
    f.put("budget:\n  run: {requests: 1}\n", &[START, &format!("id: a, kind: worker, {WORKER}, prompt: one"), "id: sub, kind: workflow, workflow: chk, goal: x", END], &["from: start, to: a", "from: a, to: sub", "from: sub, to: done"]);
    f.w.model.script(&tag("a"), vec![say("done")]);
    let id = f.start().await.id;
    let run = f.w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.flow.unwrap().current.as_str(), run.tasks[1].state), ("sub", TaskState::Parked));
    assert!(sub_of(&f, &id).is_none(), "nothing was started");
}

#[tokio::test]
async fn a_started_run_stops_at_what_the_flow_has_left() {
    let f = fl().await;
    script(&f.w.project, "ok.sh", "exit 0");
    let nodes = [START, &format!("id: a, kind: worker, {WORKER}, prompt: one"), "id: sub, kind: workflow, workflow: chk, goal: \"{{input.goal}}\"", END];
    f.put("budget:\n  run: {requests: 3}\n", &nodes, &["from: start, to: a", "from: a, to: sub", "from: sub, to: done"]);
    f.w.model.script(&tag("a"), vec![say("done")]);
    f.w.model.script(IMPL, vec![call("probe_a"), call("probe_a"), say(REPORT)]);
    f.w.model.script("Review T1: build it", vec![pass()]);
    let id = f.start().await.id;
    let sub = sub_started(&f, &id).await;
    assert_eq!((sub.cap.requests, sub.definition.budget.run.requests), (Some(2), None), "one of the three was used");
    f.w.until_state(&sub.id, RunState::AwaitingChecks).await;
    approve(&f.w, &sub.id);
    let parked = f.w.until_state(&sub.id, RunState::Parked).await;
    assert_eq!(parked.tasks[0].park.as_ref().unwrap().reason, "budget: requests of the whole run, used 2 of 2");
    assert_eq!(f.w.model.of(IMPL).len(), 2, "the third request was not sent");
    f.until_node(&id, "sub", NodeState::NeedsOwner).await;
    // The owner's own hand goes above it, in that run; what it used counts for the flow.
    f.w.engine.raise_budget(&sub.id, "T1", Scope::Run, Limits { requests: Some(9), ..Default::default() }).unwrap();
    let run = f.w.until_state(&id, RunState::Done).await;
    assert_eq!(run.usage.requests, Some(5));
}

#[tokio::test]
async fn a_run_without_any_budget_is_not_started() {
    let f = fl().await;
    one_sub(&f, "");
    let sentence = "neither the flow nor the workflow `chk` has a run budget (budget.run), and a run that a flow starts needs one";
    let refused = f.try_start(true, None).await.unwrap_err();
    assert!(matches!(&refused, EngineError::NotFound(m) if *m == format!("node `sub`: {sentence}")), "{refused}");
    // The workflow's own budget is enough, and when its file loses it while the flow runs, nothing is started.
    let whole = f.w.defs.lock().unwrap()["chk"].clone();
    f.w.defs.lock().unwrap().insert("chk".into(), whole.replace("steps:\n", "budget:\n  run: {requests: 40}\nsteps:\n"));
    f.put("", &[START, "id: ask, kind: wait_owner, text: Go on?, buttons: [Go]", "id: sub, kind: workflow, workflow: chk, goal: x", END], &["from: start, to: ask", "from: ask, to: sub, on: Go", "from: sub, to: done"]);
    let id = f.start().await.id;
    f.until_node(&id, "ask", NodeState::NeedsOwner).await;
    f.w.defs.lock().unwrap().insert("chk".into(), whole);
    f.press(&id, "ask", "Go").unwrap();
    let run = f.w.until_state(&id, RunState::Failed).await;
    assert!(run.reason.ends_with(sentence), "{}", run.reason);
    assert!(sub_of(&f, &id).is_none());
}

#[tokio::test]
async fn every_worker_node_is_held_to_the_rule_of_the_project_and_to_what_exists_now() {
    let f = fl().await;
    let node = |id: &str, more: &str| format!("id: {id}, kind: worker, {WORKER}, prompt: one{more}");
    f.put("", &[START, &node("a", ""), &node("b", ", model: \"p::cloud\""), END], &["from: start, to: a", "from: a, to: b", "from: b, to: done"]);
    super::rule::ruled(&f.w, &["p::cloud"], &[]);
    let refused = f.try_start(true, None).await.unwrap_err();
    assert!(matches!(&refused, EngineError::Invalid(m) if m.contains("project acme allows only local providers")), "the second worker too: {refused}");
    f.put(BUDGET, &[START, "id: sub, kind: workflow, workflow: gone, goal: x", END], &["from: start, to: sub", "from: sub, to: done"]);
    assert!(matches!(f.try_start(true, None).await, Err(EngineError::NotFound(_))), "a workflow that is gone");
    assert!(f.w.engine.list(None).is_empty() && f.w.model.requests() == 0);
}

#[tokio::test]
async fn a_flow_starts_twenty_times_by_hand_and_three_times_with_nobody_there_in_an_hour() {
    let f = fl().await;
    f.put("", &[START, END], &["from: start, to: done"]);
    for (attended, max, how) in [(false, 3, "with nobody there"), (true, 20, "by hand")] {
        for _ in 0..max {
            let run = f.try_start(attended, None).await.unwrap();
            f.w.until_state(&run.id, RunState::Done).await;
        }
        let refused = f.try_start(attended, None).await.unwrap_err();
        assert!(matches!(&refused, EngineError::Conflict(m) if m.starts_with(&format!("the flow f was started {max} times {how} in the last hour: wait until"))), "{refused}");
    }
    assert_eq!(f.w.engine.list(None).len(), 23, "each kind has its own count");
}

#[tokio::test]
async fn a_workflow_node_starts_a_run_linked_to_its_parent_and_waits_for_it() {
    let f = fl().await;
    script(&f.w.project, "ok.sh", "exit 0");
    one_sub(&f, BUDGET);
    // One place among the runs: the started run uses the flow's.
    f.w.engine.set_config(EngineConfig { max_runs: 1, ..f.w.engine.config() });
    f.w.model.script(IMPL, vec![say(REPORT)]);
    f.w.model.script("Review T1: build it", vec![pass()]);
    let chat = f.w.store.create("chat").await.unwrap().id;
    let id = f.try_start(true, Some(&chat)).await.unwrap().id;
    let sub = sub_started(&f, &id).await;
    assert_eq!((sub.workflow.as_str(), sub.parent_node.as_deref(), sub.origin_session.as_deref(), sub.goal.as_str()), ("chk", Some("sub"), Some(chat.as_str()), "build it"));
    assert!(sub.flow.is_none(), "a normal run of its workflow");
    // It needs the owner for its command: the flow says so, and the answer is given there.
    f.until_node(&id, "sub", NodeState::NeedsOwner).await;
    assert!(f.node(&id, "sub").ask.is_none());
    approve(&f.w, &sub.id);
    let run = f.w.until_state(&id, RunState::Done).await;
    assert_eq!(f.w.run(&sub.id).state, RunState::Done);
    let node = f.node(&id, "sub");
    let out = node.output.unwrap();
    assert_eq!((node.run.as_deref(), out.fields["run"].text(), out.fields["state"].text()), (Some(sub.id.as_str()), sub.id.clone(), "done".into()));
    assert_eq!(run.usage.requests, f.w.run(&sub.id).usage.requests, "what it used counts for the flow");
    assert_eq!(f.w.engine.list(None).len(), 2, "one run was started, once");
}

#[tokio::test]
async fn pause_and_stop_reach_the_run_a_node_started_and_continue_starts_no_second_one() {
    let f = fl().await;
    script(&f.w.project, "ok.sh", "exit 0");
    one_sub(&f, BUDGET);
    f.w.model.script(IMPL, vec![Step::Hold, Step::Hold]);
    let id = f.start().await.id;
    let sub = sub_started(&f, &id).await.id;
    f.w.until_state(&sub, RunState::AwaitingChecks).await;
    approve(&f.w, &sub);
    f.w.until_asked(&sub, IMPL, 1, 1).await;
    f.w.engine.pause_run(&id).await.unwrap();
    assert_eq!((f.w.run(&id).state, f.w.run(&sub).state), (RunState::Paused, RunState::Paused));
    f.w.engine.continue_run(&id).await.unwrap();
    f.w.until_state(&sub, RunState::Working).await;
    f.w.until_asked(&sub, IMPL, 2, 1).await;
    assert_eq!(f.w.engine.list(None).len(), 2, "the same run goes on");
    f.w.engine.stop_run(&id).await.unwrap();
    f.w.until_state(&sub, RunState::Stopped).await;
}

#[tokio::test]
async fn nobody_there_a_worker_that_would_ask_is_stopped_and_its_node_held() {
    let f = fl().await;
    one_worker(&f, "");
    f.w.model.script(&tag("a"), vec![Step::Hold, say("done")]);
    let id = f.try_start(false, None).await.unwrap().id;
    f.w.until_asked(&id, &tag("a"), 1, 1).await;
    until(10, "the worker's record", || !f.w.run(&id).tasks[0].workers.is_empty()).await;
    assert_eq!(f.w.engine.unattended_flow_of(&f.w.run(&id).run_session), Some(id.clone()));
    let (engine, worker) = (f.w.engine.clone(), f.w.session_of(&id, "a", "implementer"));
    let asked = tokio::spawn(async move { engine.ask(&worker, "May I delete it?", vec![], true, &CancellationToken::new()).await });
    let node = f.until_node(&id, "a", NodeState::NeedsOwner).await;
    let ask = node.ask.unwrap();
    assert_eq!((ask.kind, ask.buttons.as_slice()), (AskKind::Held, [CONTINUE.to_string()].as_slice()));
    until(10, "the worker is stopped", || f.w.running_workers(&id) == 0).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!((f.w.run(&id).state, f.w.model.of(&tag("a")).len()), (RunState::Working, 1), "nothing proceeds");
    asked.abort();
    // The owner is there now, for this node: it starts again and may ask.
    f.press(&id, "a", CONTINUE).unwrap();
    assert_eq!(f.w.engine.unattended_flow_of(&f.w.run(&id).run_session), None);
    let run = f.w.until_state(&id, RunState::Done).await;
    assert!(!run.flow.unwrap().node("a").unwrap().owner_there, "only for that node");
    assert_eq!(f.w.model.of(&tag("a")).len(), 2);
}

#[tokio::test]
async fn nobody_there_a_workflow_with_commands_nobody_approved_is_held() {
    let f = fl().await;
    script(&f.w.project, "ok.sh", "touch ran");
    one_sub(&f, BUDGET);
    let id = f.try_start(false, None).await.unwrap().id;
    let node = f.until_node(&id, "sub", NodeState::NeedsOwner).await;
    assert!(node.ask.unwrap().text.contains("not approved for this project"));
    assert!(sub_of(&f, &id).is_none() && !f.w.project.join("ran").exists());
    f.press(&id, "sub", CONTINUE).unwrap();
    let sub = sub_started(&f, &id).await;
    f.w.until_state(&sub.id, RunState::AwaitingChecks).await;
    f.w.engine.stop_run(&id).await.unwrap();
    f.w.until_state(&sub.id, RunState::Stopped).await;
}

#[tokio::test]
async fn nobody_there_what_a_started_run_would_ask_pauses_it_and_holds_the_node() {
    let f = fl().await;
    script(&f.w.project, "ok.sh", "exit 0");
    let project = std::fs::canonicalize(&f.w.project).unwrap().to_string_lossy().to_string();
    let checks = f.w.engine.definition("chk").unwrap().checks;
    f.w.engine.approvals().unwrap().approve(&project, &checks, chrono::Utc::now()).unwrap();
    one_sub(&f, BUDGET);
    f.w.model.script(IMPL, vec![Step::Hold, say(REPORT)]);
    f.w.model.script("Review T1: build it", vec![pass()]);
    let id = f.try_start(false, None).await.unwrap().id;
    let sub = sub_started(&f, &id).await.id;
    f.w.until_asked(&sub, IMPL, 1, 1).await;
    assert_eq!(f.w.engine.unattended_flow_of(&f.w.run(&sub).run_session), Some(sub.clone()));
    assert!(f.w.engine.hold_unattended(&sub, "shell needs your approval"));
    f.w.until_state(&sub, RunState::Paused).await;
    assert!(f.until_node(&id, "sub", NodeState::NeedsOwner).await.ask.unwrap().text.starts_with("shell needs your approval, and nobody was there"));
    f.press(&id, "sub", CONTINUE).unwrap();
    f.w.until_state(&id, RunState::Done).await;
    assert_eq!(f.w.engine.list(None).len(), 2, "the same run went on");
    assert!(!f.w.engine.hold_unattended(&id, "x"), "an ended run is not held");
}

#[tokio::test]
async fn an_attended_flow_is_asked_as_always() {
    let f = fl().await;
    one_worker(&f, "");
    f.w.model.script(&tag("a"), vec![Step::Hold]);
    let id = f.start().await.id;
    f.w.until_asked(&id, &tag("a"), 1, 1).await;
    assert_eq!(f.w.engine.unattended_flow_of(&f.w.run(&id).run_session), None);
    assert!(!f.w.engine.hold_unattended(&id, "x"));
    assert_eq!(f.node(&id, "a").state, NodeState::Running);
    f.w.engine.stop_run(&id).await.unwrap();
}
