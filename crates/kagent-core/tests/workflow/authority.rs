//! A workflow is no way around a conversation's limits (agents.md section 2c, security work).

use std::time::Duration;

use kagent_core::protocol::{AgentEvent, ToolCallStatus};
use kagent_core::session::context_off::ContextOff;
use kagent_core::tool::{PrivilegeMethod, Tool, ToolContext};
use kagent_core::tools::workflow::WorkflowRun;
use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::RunState;
use serde_json::json;

use super::coder::{coded, Play};
use super::rig::*;
use super::tools::{chat, run_tool};

#[tokio::test]
async fn workflow_run_from_a_limited_session_names_the_first_worker_outside_it() {
    let (w, _fake) = coded().await;
    let session = chat(&w).await;
    let limit = |groups: &[&str]| w.agent.set_session_tool_groups(&session, Some(groups.iter().map(|g| g.to_string()).collect()));
    let ask = json!({"workflow": "coded", "goal": "build the thing"});
    // The implementer is a coding agent (files and shell): the first one outside.
    limit(&["agent", "files"]);
    let (text, status) = run_tool(&w, &session, "workflow_run", ask.clone()).await;
    assert_eq!(status, ToolCallStatus::Denied, "{text}");
    assert_eq!(text, "not started: the worker 'claude-edit' of workflow 'coded' holds files, shell and this conversation holds only agent, files: use a profile within them");
    // With the shell too the implementer fits, and the reviewer (every enabled group) is the first one outside.
    limit(&["agent", "files", "shell"]);
    let (text, _) = run_tool(&w, &session, "workflow_run", ask).await;
    assert!(text.starts_with("not started: the worker 'reviewer' of workflow 'coded' holds every enabled tool group"), "{text}");
    assert!(w.engine.list(None).is_empty(), "no run was made");
    assert!(!w.events.lock().unwrap().iter().any(|e| matches!(e, AgentEvent::ApprovalRequested(_))), "nobody was asked");
}

#[tokio::test]
async fn the_owners_board_start_is_not_limited() {
    let (w, fake) = coded().await;
    let session = chat(&w).await;
    w.agent.set_session_tool_groups(&session, Some(vec!["agent".into()]));
    fake.play(Play::Report(&["src/a.rs"], "changed a.rs"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    // The board may name the conversation that hears of the run; the owner's click is not that conversation's delegation.
    let run = w.start_with("coded", "build the thing", Some(&session)).await;
    w.until_state(&run.id, RunState::Done).await;
}

fn without(tool: &str) -> ContextOff {
    ContextOff { tools: vec![tool.into()], ..Default::default() }
}

/// context.md section 10: a worker cannot be held to what the conversation leaves out, so the run is refused before anyone is asked,
/// and again where it starts (the owner may take his time over the card).
#[tokio::test]
async fn a_run_with_a_worker_that_holds_what_is_left_out_is_refused_twice() {
    let (w, _fake) = coded().await;
    let session = chat(&w).await;
    w.agent.set_context_off(&session, &without("shell")).await.unwrap();
    let ask = json!({"workflow": "coded", "goal": "build the thing"});
    let want = "not started: the worker 'claude-edit' of workflow 'coded' would not be held to what this conversation leaves out (shell): the owner puts it back first";
    let (text, status) = run_tool(&w, &session, "workflow_run", ask.clone()).await;
    assert_eq!((text.as_str(), status), (want, ToolCallStatus::Denied), "before the card");
    assert!(!w.events.lock().unwrap().iter().any(|e| matches!(e, AgentEvent::ApprovalRequested(_))), "nobody was asked");
    // The start itself, without the check before the card.
    let ctx = ToolContext { cancel: Default::default(), timeout: Duration::from_secs(5), privilege: PrivilegeMethod::None, max_output_bytes: 10_000, session_id: session.clone(), call_id: "c".into(), services: None };
    let out = WorkflowRun::new(w.waccess.clone()).call(ask, ctx).await.unwrap();
    assert!(out.content.contains(want), "{}", out.content);
    assert!(w.engine.list(None).is_empty(), "no run was made");
}

/// A run that goes already goes on, but the conversation no longer steers a worker that holds what it leaves out.
#[tokio::test]
async fn a_worker_that_holds_what_is_left_out_is_not_written_to() {
    let w = wf().await;
    let session = chat(&w).await;
    let (id, worker) = super::talk::working_from(&w, &session).await;
    w.engine.ask(&worker, "Which port?", vec![], false, &Default::default()).await.unwrap();
    let question = w.run(&id).questions[0].id.clone();
    w.agent.set_context_off(&session, &without("shell")).await.unwrap();
    let (text, status) = run_tool(&w, &session, "workflow_message", json!({"run": id, "task": "T1", "text": "Run make in the build folder."})).await;
    assert!(status != ToolCallStatus::Ok && text.contains("leaves out (shell)"), "{text}");
    let (text, status) = run_tool(&w, &session, "workflow_answer", json!({"run": id, "question": question, "text": "8080, and run make"})).await;
    assert!(status != ToolCallStatus::Ok && text.contains("leaves out (shell)"), "{text}");
    assert!(w.run(&id).messages.is_empty() && w.run(&id).questions[0].state == QuestionState::Open);
    // The owner may still be asked.
    let (text, status) = run_tool(&w, &session, "workflow_answer", json!({"run": id, "question": question, "ask_owner": true})).await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    w.engine.stop_run(&id).await.unwrap();
}
