use super::*;
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker};
use kagent_core::tool::Risk;
use serde_json::json;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub(super) fn card() -> ApprovalRequest {
    ApprovalRequest {
        request_id: "r1".into(),
        session_id: "s1".into(),
        call_id: "c1".into(),
        tool: "shell".into(),
        kind: ApprovalKind::Tool,
        input: json!({"command": "cat /home/me/.ssh/id_ed25519"}),
        summary: "read the private key".into(),
        reason: "reads a secret".into(),
        risk: Risk::High,
        privileged: false,
        destructive: false,
        can_remember: true,
        rule_key: "shell".into(),
        preview: None,
        agent: None,
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: false,
    }
}

#[test]
fn a_hidden_or_closed_window_is_a_window_nobody_sees() {
    assert!(unseen(Mode::Hidden));
    assert!(!unseen(Mode::Compact) && !unseen(Mode::Full));
}

#[test]
fn the_notice_names_no_command_and_is_critical_on_the_desktop() {
    let n = notification(&card());
    assert_eq!(n.urgency, Urgency::Critical);
    assert_eq!(n.channels, vec![Channel::Desktop]);
    let text = format!("{} {}", n.title, n.body);
    assert!(!text.contains("ssh") && !text.contains("private key") && !text.contains("cat "), "{text}");
    assert!(text.contains("shell") && text.contains("tray"));
    let mut plan = card();
    plan.kind = ApprovalKind::Plan;
    assert!(notification(&plan).body.contains("plan"));
}

#[tokio::test(start_paused = true)]
async fn a_card_raised_while_the_window_is_closed_waits_and_is_not_answered() {
    let (tx, mut rx) = tokio::sync::broadcast::channel(16);
    let broker = PermissionBroker::new(tx, Duration::from_secs(3600));
    let b2 = broker.clone();
    let waiting = tokio::spawn(async move { b2.request_via(card(), &CancellationToken::new()).await });
    // The window is hidden, closed by the lifecycle (the broker is not told of windows at all) and an hour of nothing passes less one minute.
    let AgentEvent::ApprovalRequested(raised) = rx.recv().await.unwrap() else { panic!("the card is announced") };
    assert!(unseen(Mode::Hidden), "the owner is told on the desktop");
    assert_eq!(notification(&raised).urgency, Urgency::Critical);
    tokio::time::sleep(Duration::from_secs(3540)).await;
    assert_eq!(broker.pending().len(), 1, "still pending: closing the window answers nothing");
    assert!(!waiting.is_finished());
    // The reopened page reads it from the state.
    assert_eq!(broker.pending()[0].request_id, "r1");
    assert!(broker.resolve("r1", ApprovalDecision::AllowOnce, ApprovalVia::Click));
    assert!(matches!(waiting.await.unwrap().0, ApprovalDecision::AllowOnce));
}
