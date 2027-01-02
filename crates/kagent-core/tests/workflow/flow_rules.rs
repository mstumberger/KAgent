//! Rules of the flows that nothing else would notice when they are gone (flows.md sections 2.3, 2.5 and 2.7, security work).

use std::sync::Arc;

use kagent_core::workflow::flow::{FlowDefinition, FlowBy, FlowStart, Known, NodeState};
use kagent_core::workflow::{EngineError, RunState, TaskState};

use super::checks::{approve, script};
use super::flow_rig::*;
use super::rig::*;

const END: &str = "id: done, kind: end, result: ok";
const BAD: &str = "id: bad, kind: end, result: ok";
const START: &str = "id: start, kind: start";

#[tokio::test]
async fn a_failed_step_of_a_flow_is_not_retried() {
    let f = fl().await;
    f.put("", &[START, &format!("id: a, kind: worker, {WORKER}, prompt: one"), END], &["from: start, to: a", "from: a, to: done"]);
    f.w.model.script(&tag("a"), vec![fail("400 no"), say("never asked")]);
    let id = f.start().await.id;
    let run = f.w.until_state(&id, RunState::Failed).await;
    assert_eq!(run.task("a").unwrap().state, TaskState::Failed, "what Retry is for in a workflow's run");
    let refused = f.w.engine.retry_task(&id, "a").await.unwrap_err();
    assert!(matches!(&refused, EngineError::Conflict(m) if m.starts_with("the run is a flow's: a step is not retried")), "{refused}");
    assert_eq!((f.w.run(&id).state, f.w.model.of(&tag("a")).len()), (RunState::Failed, 1));
}

#[tokio::test]
async fn a_check_whose_approved_script_a_worker_changed_never_runs_and_takes_no_edge() {
    let f = fl().await;
    script(&f.w.project, "t.sh", "exit 0");
    let a = format!("id: a, kind: worker, {WORKER}, prompt: one");
    f.put("", &[START, &a, "id: tests, kind: check, argv: [sh, t.sh]", END, BAD], &["from: start, to: a", "from: a, to: tests", "from: tests, to: done", "from: tests, to: bad, on: failed"]);
    let release = Arc::new(tokio::sync::Notify::new());
    f.w.model.script(&tag("a"), vec![Step::Gate(release.clone(), kagent_core::model::ModelResponse { text: "done".into(), ..Default::default() })]);
    let id = f.start().await.id;
    approve(&f.w, &id);
    f.w.until_asked(&id, &tag("a"), 1, 1).await;
    script(&f.w.project, "t.sh", "touch ran; exit 1");
    release.notify_one();
    until(10, "the run stands or ended", || f.w.run(&id).state != RunState::Working).await;
    let run = f.w.run(&id);
    assert!(matches!(run.state, RunState::AwaitingChecks | RunState::Failed), "{:?} {}", run.state, run.reason);
    let flow = run.flow.unwrap();
    assert!(flow.node("bad").unwrap().rounds == 0 && flow.node("done").unwrap().rounds == 0, "no edge was taken: {:?}", flow.nodes);
    assert!(!f.w.project.join("ran").exists(), "what the worker wrote did not run");
}

#[tokio::test]
async fn a_goal_that_grew_too_long_fails_its_node() {
    let f = fl().await;
    let goal = format!("id: sub, kind: workflow, workflow: chk, goal: \"{} {{{{nodes.a.text}}}}\"", "x".repeat(7_000));
    f.put(BUDGET, &[START, &format!("id: a, kind: worker, {WORKER}, prompt: one"), &goal, END], &["from: start, to: a", "from: a, to: sub", "from: sub, to: done"]);
    f.w.model.script(&tag("a"), vec![say(&"y".repeat(3_000))]);
    let id = f.start().await.id;
    let run = f.w.until_state(&id, RunState::Failed).await;
    assert_eq!(run.reason, "the node `sub` failed: the goal for the workflow chk is over 8000 characters with what the nodes gave");
    assert_eq!((f.node(&id, "sub").state, f.w.engine.list(None).len()), (NodeState::Failed, 1), "nothing was started");
}

/// The engine does not trust who gives it a definition: it checks at the start what was checked when the file was read.
#[tokio::test]
async fn the_engine_checks_a_definition_itself_at_the_start() {
    let f = fl().await;
    let shipped = definitions(f.w.defs.clone());
    f.w.engine.set_flows(Arc::new(move |name: &str| {
        let any = |_: &str| shipped("implement-review");
        let text = text(BUDGET, &[START, "id: sub, kind: workflow, workflow: gone, goal: x", END], &["from: start, to: sub", "from: sub, to: done"]);
        FlowDefinition::parse(&text, name, &Known { profile: &|_, _| true, workflow: &any, tool: &|_, _| None, skill: &|_| true })
    }));
    let start = FlowStart { flow: "f".into(), project: f.w.project.to_string_lossy().to_string(), goal: "g".into(), origin_session: None, by: FlowBy::Hand };
    let refused = f.w.engine.start_flow(start).await.unwrap_err();
    assert!(matches!(&refused, EngineError::Invalid(m) if m == "node `sub`: there is no workflow `gone`"), "{refused}");
    assert!(f.w.engine.list(None).is_empty());
}
