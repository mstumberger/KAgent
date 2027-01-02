//! Work nobody attends (permission/unattended.rs, session-goal.md section 6) through the loop with a real subagent: a child that such a
//! turn started is judged as in `ask` after that turn has ended, and so is the turn its report starts. In `full`, where nothing else asks.

use std::sync::Arc;

use kagent_core::agent::children::ChildStatus;
use kagent_core::model::ModelResponse;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionMode};
use kagent_core::protocol::ToolCall;
use serde_json::json;
use tokio::sync::Notify;

use super::rig::*;

/// The card that waits for `tool` in `session`; the test fails when none comes (the call ran unasked).
async fn card(r: &Rig, session: &str, tool: &str) -> ApprovalRequest {
    let mut found = None;
    until(10, &format!("a card for {tool} in {session}"), || {
        found = r.agent.broker().pending().into_iter().find(|c| c.session_id == session && c.tool == tool);
        found.is_some()
    })
    .await;
    found.unwrap()
}

fn deny(r: &Rig, card: &ApprovalRequest) {
    r.agent.broker().resolve(&card.request_id, ApprovalDecision::Deny { reason: Some("not without the owner".into()) }, ApprovalVia::Rule);
}

#[tokio::test]
async fn a_child_of_an_unattended_turn_asks_in_full_control_after_that_turn_and_so_does_the_turn_its_report_starts() {
    let release = Arc::new(Notify::new());
    let change = ModelResponse { tool_calls: vec![ToolCall { id: "call_probe_c".into(), name: "probe_c".into(), input: json!({}) }], ..Default::default() };
    let r = rig(
        &[
            ("parent", vec![run("job-a"), say("started it"), call("probe_c", json!({})), say("the report is read"), call("probe_c", json!({})), say("done for the owner")]),
            // The child changes something only after the turn that started it is over.
            ("job-a", vec![Step::Gate { release: release.clone(), response: change }, say("the child's answer")]),
        ],
        PermissionMode::Full,
    )
    .await;
    let engine = r.agent.permissions().clone();
    engine.set_unattended(&r.session, true);
    turn(&r, "work on the goal").await;
    engine.set_unattended(&r.session, false);
    let kid = kids(&r, 1).await.remove(0).id;
    assert!(engine.is_unattended(&kid) && !engine.is_unattended(&r.session), "the child keeps the mark, the conversation gave it back");

    release.notify_one();
    let asked = card(&r, &kid, "probe_c").await;
    deny(&r, &asked);
    wait_status(&r, &kid, ChildStatus::Done).await;
    assert!(results(&r, &kid, "probe_c").await[0].content.contains("not without the owner"), "the child's change did not run");

    // The child's report starts a turn of the parent that nobody attends either.
    let asked = card(&r, &r.session, "probe_c").await;
    assert!(engine.is_unattended(&r.session));
    deny(&r, &asked);
    wait_turns(&r, &r.session, 2).await;
    assert!(results(&r, &r.session, "probe_c").await[0].content.contains("not without the owner"));

    // The owner's own next turn is judged by the mode again: in full control the same call runs unasked.
    turn(&r, "now I am here").await;
    assert!(!engine.is_unattended(&r.session));
    let mine = results(&r, &r.session, "probe_c").await;
    assert!(mine.len() == 2 && !mine[1].content.contains("not without the owner"), "{mine:?}");
    assert!(r.agent.broker().pending().is_empty());
}

#[tokio::test]
async fn a_child_the_owners_own_turn_started_is_judged_by_the_mode_while_a_turn_nobody_attends_runs() {
    let release = Arc::new(Notify::new());
    let change = ModelResponse { tool_calls: vec![ToolCall { id: "call_probe_c".into(), name: "probe_c".into(), input: json!({}) }], ..Default::default() };
    let r = rig(&[("parent", vec![run("job-a"), say("started it")]), ("job-a", vec![Step::Gate { release: release.clone(), response: change }, say("the child's answer")])], PermissionMode::Full).await;
    turn(&r, "start it for me").await;
    let kid = kids(&r, 1).await.remove(0).id;
    r.agent.permissions().set_unattended(&r.session, true);
    release.notify_one();
    wait_status(&r, &kid, ChildStatus::Done).await;
    r.agent.permissions().set_unattended(&r.session, false);
    assert!(results(&r, &kid, "probe_c").await[0].content.contains("probe_c"), "it ran: the owner started this child himself");
    assert!(r.agent.broker().pending().is_empty());
}
