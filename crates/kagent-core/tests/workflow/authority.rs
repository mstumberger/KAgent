//! A workflow is no way around a conversation's limits (agents.md section 2c, security work).

use kagent_core::protocol::{AgentEvent, ToolCallStatus};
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
