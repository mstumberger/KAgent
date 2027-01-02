//! A flow as a run in the daemon (flows.md sections 2.6 to 2.9): the bodies of the routes, the row, and the cards with nobody there.

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia};
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::flow::{FlowBy, FlowRun, FlowStart, NodeState, CONTINUE};
use kagent_core::workflow::{Run, RunState};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::flow_run::{answer, follow_cards, start, DENIED};
use super::tests::{rig, rig_with, Hang};
use super::{http, Runs};
use crate::server::HttpError;
use crate::tasks::runner::{AgentRunner, TaskRunner};

fn refused(r: Result<Run, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, message) = r.unwrap_err();
    (status, message)
}

fn put(runs: &Runs, nodes: Value, edges: Value) {
    runs.create_flow(&json!({"definition": {"name": "mine", "description": "d", "nodes": nodes, "edges": edges}})).unwrap();
}

fn folder(dir: &tempfile::TempDir) -> String {
    let p = dir.path().join("proj");
    std::fs::create_dir_all(&p).unwrap();
    p.to_string_lossy().to_string()
}

async fn until(what: &str, pred: impl Fn() -> bool) {
    for _ in 0..500 {
        if pred() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what}");
}

#[tokio::test]
async fn the_owner_starts_a_flow_answers_its_node_and_reads_it_as_a_run() {
    let (runs, dir) = rig().await;
    let (e, p) = (&runs.engine, folder(&dir));
    put(&runs, json!([{"id": "start", "kind": "start"}, {"id": "ask", "kind": "wait_owner", "text": "Go on?", "buttons": ["Yes", "No"]}, {"id": "done", "kind": "end", "result": "ok"}, {"id": "bad", "kind": "end", "result": "failed"}]), json!([{"from": "start", "to": "ask"}, {"from": "ask", "to": "done", "on": "Yes"}, {"from": "ask", "to": "bad", "on": "No"}]));
    assert_eq!(refused(start(e, "nope", &json!({"project": p, "goal": "g"})).await).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(start(e, "mine", &json!({"project": "/no/such/folder", "goal": "g"})).await).0, StatusCode::BAD_REQUEST);
    let (status, why) = refused(start(e, "mine", &json!({"project": p, "goal": "g", "attended": false})).await);
    assert!(status == StatusCode::BAD_REQUEST && why.contains("unknown field `attended`"), "{why}");
    let run = http::start(e, &json!({"workflow": "mine", "project": p, "goal": "g"}), true).await;
    assert_eq!(refused(run).0, StatusCode::BAD_REQUEST, "the start of a workflow starts no flow");
    let id = start(e, "mine", &json!({"project": p, "goal": "g", "session": "s1"})).await.unwrap().id;
    until("the question", || e.get(&id).unwrap().waits_for_owner()).await;
    let run = e.get(&id).unwrap();
    assert!(run.flow.as_ref().unwrap().attended);
    let row = http::summary(&run);
    assert_eq!((&row["kind"], &row["state"], &row["needsOwner"], &row["originSession"], &row["parentRun"]), (&json!("flow"), &json!("working"), &json!(true), &json!("s1"), &Value::Null), "{row}");
    let view = http::run_json(&run);
    assert_eq!((&view["flow"]["current"], &view["flow"]["nodes"][1]["ask"]["buttons"]), (&json!("ask"), &json!(["Yes", "No"])));
    // As the page gets it and sends it back.
    let since = view["flow"]["nodes"][1]["ask"]["since"].clone();
    let says = |button: &str| json!({"button": button, "since": since});
    assert_eq!(refused(answer(e, &id, "ask", &says("Maybe"))).0, StatusCode::BAD_REQUEST);
    assert_eq!(refused(answer(e, &id, "ask", &json!({"text": "Yes", "since": since}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(refused(answer(e, &id, "ask", &json!({"button": "Yes"}))).0, StatusCode::BAD_REQUEST, "an answer names its question");
    let (status, why) = refused(answer(e, &id, "ask", &json!({"button": "Yes", "since": "2026-01-01T10:00:00Z"})));
    assert!(status == StatusCode::CONFLICT && why.contains("read its question again"), "{why}");
    assert_eq!(refused(answer(e, &id, "start", &says("Yes"))).0, StatusCode::CONFLICT);
    assert_eq!(refused(answer(e, &id, "gone", &says("Yes"))).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(answer(e, "run_nope", "ask", &says("Yes"))).0, StatusCode::NOT_FOUND);
    answer(e, &id, "ask", &says("Yes")).unwrap();
    until("the end", || e.get(&id).unwrap().state == RunState::Done).await;
}

#[test]
fn a_row_says_what_kind_of_run_it_is_and_who_started_it() {
    let mut run = super::tests::sample("/p", RunState::Done, vec![]);
    assert_eq!((&http::summary(&run)["kind"], &http::summary(&run)["parentRun"]), (&json!("workflow"), &Value::Null));
    run.parent_run = Some("run_a".into());
    run.parent_node = Some("sub".into());
    let row = http::summary(&run);
    assert_eq!((&row["kind"], &row["parentRun"], &row["parentNode"]), (&json!("workflow"), &json!("run_a"), &json!("sub")));
}

fn card(session: &str) -> ApprovalRequest {
    serde_json::from_value(json!({"requestId": "req", "sessionId": session, "callId": "c", "tool": "shell", "input": {}, "summary": "rm x", "reason": "", "risk": "high", "privileged": false, "canRemember": false, "ruleKey": "shell"})).unwrap()
}

/// A flow with one worker that never answers, and the follower of the cards.
async fn working(attended: bool) -> (Arc<Runs>, tempfile::TempDir, broadcast::Sender<AgentEvent>, String, String) {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let p = folder(&dir);
    put(&runs, json!([{"id": "start", "kind": "start", "by": ["hand", "schedule"]}, {"id": "a", "kind": "worker", "worker": {"kind": "subagent", "profile": "implementer"}, "prompt": "one"}, {"id": "done", "kind": "end", "result": "ok"}]), json!([{"from": "start", "to": "a"}, {"from": "a", "to": "done"}]));
    let (events, _) = broadcast::channel(64);
    let runner: Arc<dyn TaskRunner> = Arc::new(AgentRunner { agent: runs.engine.agent().clone(), runs: Some(runs.engine.clone()), keeper: None, events: events.clone() });
    follow_cards(runner, runs.engine.clone());
    let id = runs.engine.start_flow(FlowStart { flow: "mine".into(), project: p, goal: "g".into(), origin_session: None, by: if attended { FlowBy::Hand } else { FlowBy::Schedule("task_fl_mine".into()) } }).await.unwrap().id;
    until("the worker", || !runs.engine.get(&id).unwrap().tasks[0].workers.is_empty()).await;
    let worker = runs.engine.get(&id).unwrap().tasks[0].workers[0].session.clone();
    (runs, dir, events, id, worker)
}

async fn ask(runs: &Runs, events: &broadcast::Sender<AgentEvent>, session: &str) -> Option<(ApprovalDecision, ApprovalVia)> {
    let (broker, one, cancel) = (runs.engine.agent().broker().clone(), card(session), CancellationToken::new());
    let waits = { let (one, cancel) = (one.clone(), cancel.clone()); tokio::spawn(async move { broker.request_via(one, &cancel).await }) };
    while runs.engine.agent().broker().pending().is_empty() {
        tokio::task::yield_now().await;
    }
    events.send(AgentEvent::ApprovalRequested(one)).unwrap();
    let answer = tokio::time::timeout(Duration::from_millis(500), waits).await;
    cancel.cancel();
    answer.ok().map(|a| a.unwrap())
}

#[tokio::test]
async fn nobody_there_a_card_is_denied_at_once_and_the_node_is_held() {
    let (runs, _dir, events, id, worker) = working(false).await;
    assert_eq!(ask(&runs, &events, &worker).await, Some((ApprovalDecision::Deny { reason: Some(DENIED.into()) }, ApprovalVia::Rule)));
    let node = runs.engine.get(&id).unwrap().flow.unwrap().node("a").unwrap().clone();
    let held = node.ask.unwrap();
    assert!(node.state == NodeState::NeedsOwner && held.text.starts_with("`shell` needs your approval") && !held.text.contains("rm x"), "{}", held.text);
    assert_eq!(held.buttons, [CONTINUE]);
    assert_eq!(ask(&runs, &events, "somebody-else").await, None, "a conversation of the owner is asked as always");
    runs.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn with_the_owner_there_a_card_waits_for_an_answer() {
    let (runs, _dir, events, id, worker) = working(true).await;
    assert_eq!(ask(&runs, &events, &worker).await, None);
    assert_eq!(runs.engine.get(&id).unwrap().flow.unwrap().node("a").unwrap().state, NodeState::Running);
    runs.engine.stop_run(&id).await.unwrap();
}

#[test]
fn telegrams_end_message_has_no_text_of_a_node() {
    let mut run = super::tests::sample("/p", RunState::Failed, vec![]);
    run.report = "- tests (check): failed\n    exit status 1 sk-printed-4711".into();
    let text = |run: &Run| crate::bots::runs_tg::end_text(&crate::bots::runs_api::RunView::of(run));
    assert!(text(&run).contains("sk-printed-4711"), "a workflow's report is sent as always");
    let def = serde_json::from_value(json!({"name": "mine", "description": "d", "nodes": [{"id": "start", "kind": "start"}, {"id": "done", "kind": "end", "result": "ok"}], "edges": [{"from": "start", "to": "done", "on": "ok"}]})).unwrap();
    run.flow = Some(FlowRun::new(def, true, chrono::Utc::now()));
    assert!(text(&run).contains("the flow stands at `start`") && !text(&run).contains("sk-printed-4711"), "{}", text(&run));
}

/// The daemon's own lookup reads the folder at the start: a file that was good when it was saved starts nothing when what it names is gone.
#[tokio::test]
async fn a_flow_whose_workflow_is_gone_starts_nothing() {
    let (runs, dir) = rig().await;
    let (e, p) = (&runs.engine, folder(&dir));
    runs.create(&json!({"definition": {"name": "own", "description": "d", "steps": [{"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}}, {"id": "build", "role": "implementer", "for_each": "task", "worker": {"kind": "subagent", "profile": "implementer"}}, {"id": "wrap", "role": "orchestrator", "do": "summary"}]}})).unwrap();
    let def = json!({"name": "mine", "description": "d", "budget": {"run": {"requests": 40}}, "nodes": [{"id": "start", "kind": "start"}, {"id": "sub", "kind": "workflow", "workflow": "own", "goal": "x"}, {"id": "done", "kind": "end", "result": "ok"}], "edges": [{"from": "start", "to": "sub"}, {"from": "sub", "to": "done"}]});
    runs.create_flow(&json!({"definition": def})).unwrap();
    runs.remove("own").unwrap();
    let (status, why) = refused(start(e, "mine", &json!({"project": p, "goal": "g"})).await);
    assert!(status == StatusCode::NOT_FOUND && why.contains("node `sub`: there is no workflow `own`"), "{status} {why}");
    assert!(e.list(None).is_empty());
}
