//! Case G14: an answer for a card that no longer exists resolves nothing and the route answers 404.

use std::time::Duration;

use axum::http::StatusCode;
use kagent_core::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest, PermissionBroker};
use kagent_core::protocol::AgentEvent;
use kagent_core::tool::Risk;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::api::answer_card;

fn card(id: &str) -> ApprovalRequest {
    ApprovalRequest {
        request_id: id.into(),
        session_id: "s".into(),
        call_id: "c".into(),
        tool: "shell".into(),
        kind: ApprovalKind::Tool,
        input: Value::Null,
        summary: String::new(),
        reason: String::new(),
        risk: Risk::Medium,
        privileged: false,
        destructive: false,
        can_remember: true,
        rule_key: String::new(),
        preview: None,
        agent: None,
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: false,
    }
}

fn status(broker: &PermissionBroker, id: &str, decision: &str) -> StatusCode {
    match answer_card(broker, id, &json!({ "decision": decision }), None) {
        Ok(answered) => answered.status(),
        Err(e) => e.0,
    }
}

#[tokio::test]
async fn an_answer_for_a_card_of_before_a_restart_resolves_nothing() {
    let (events, mut rx) = broadcast::channel::<AgentEvent>(8);
    let old = PermissionBroker::new(events, Duration::from_secs(30));
    let cancel = CancellationToken::new();
    let waiting = tokio::spawn({
        let (old, cancel) = (old.clone(), cancel.clone());
        async move { old.request(card("card-1"), &cancel).await }
    });
    assert!(matches!(rx.recv().await, Ok(AgentEvent::ApprovalRequested(_))));
    // The daemon that starts again has a broker of its own, with no card.
    let new = PermissionBroker::new(broadcast::channel(8).0, Duration::from_secs(30));
    for decision in ["allowOnce", "allowSession", "allowAlways"] {
        assert_eq!(status(&new, "card-1", decision), StatusCode::NOT_FOUND, "{decision}");
    }
    assert!(new.pending().is_empty());
    assert_eq!(status(&old, "card-2", "allowOnce"), StatusCode::NOT_FOUND, "an id that never was");
    assert_eq!(old.pending().len(), 1, "the card that waits still waits");
    cancel.cancel();
    assert!(matches!(waiting.await.unwrap(), ApprovalDecision::Deny { .. }));
    assert_eq!(status(&old, "card-1", "allowOnce"), StatusCode::NOT_FOUND, "an answer after the cancel");
}
