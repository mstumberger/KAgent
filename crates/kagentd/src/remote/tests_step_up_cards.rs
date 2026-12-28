//! A card that needs a Step-up, answered through the production door (remote.md sections 9.2 A and 9.4). The rig is that of `tests_step_up.rs`.

use kagent_core::permission::{ApprovalDecision, ApprovalRequest};
use kagent_core::remote::step_up::sha256;
use serde_json::{json, Value};

use super::tests::PHONE;
use super::tests_door::{auth, OWNER};
use super::tests_step_up::{card, Desk, OTHER};

#[tokio::test]
async fn a_dangerous_card_is_allowed_by_its_signature_and_an_ordinary_one_as_ever() {
    let d = Desk::new().await;
    let allow = r#"{"decision":"allowOnce"}"#;
    let wait = d.card_up(card()).await;
    for decision in ["allowOnce", "allowSession", "allowAlways"] {
        assert_eq!(d.phone(None, "POST", "/api/approvals/r-1", &json!({"decision": decision}).to_string()).await.code(), (403, "step_up_required"));
    }
    assert_eq!(d.phone(None, "POST", "/api/approvals/r-1", r#"{"decision":"answer","answer":{}}"#).await.code(), (403, "step_up_required"));
    let asked = d.asks_card("allowOnce").await;
    let content: Value = serde_json::from_str(asked["content"].as_str().unwrap()).unwrap();
    assert_eq!((&content["summary"], &content["input"]), (&json!("upgrade 3 packages"), &json!({"upgrade": true})), "what the phone shows is the daemon's own card");
    assert!(asked["statement"].as_str().unwrap().contains(&format!("\nkind: approval\nsubject: r-1\ndecision: allowOnce\ndigest: {}\n", sha256(asked["content"].as_str().unwrap().as_bytes()))));

    // Wrong ones: each uses its challenge up, and the card still waits.
    let header = d.step_up.header(&asked);
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", r#"{"decision":"allowAlways"}"#).await.code(), (403, "step_up_mismatch"), "another decision");
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", allow).await.code(), (403, "step_up_unknown"));
    d.forgive();
    for (target, body) in [("/api/approvals/r-2", allow), ("/api/approvals/r-1?x=1", allow), ("/api/approvals/r%2D1", allow), ("/api/hooks", allow), ("/api/approvals/r-1", "{}"), ("/api/approvals/r-1", r#"{"decision":"answer","answer":{}}"#)] {
        let header = d.step_up.header(&d.asks_card("allowOnce").await);
        assert_eq!(d.phone(Some(&header), "POST", target, body).await.code(), (403, "step_up_mismatch"), "{target} {body}");
        d.forgive();
    }
    let header = d.device.header(&d.asks_card("allowOnce").await);
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", allow).await.code(), (403, "step_up_bad_signature"));
    d.forgive();
    let other = d.as_device(OTHER, Some(&d.others.header(&d.asks_card("allowOnce").await)), "POST", "/api/approvals/r-1", allow).await;
    assert_eq!(other.code(), (403, "step_up_unknown"), "the challenge of another phone");
    let header = d.step_up.header(&d.asks("POST", "/api/hooks", allow).await);
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", allow).await.code(), (403, "step_up_mismatch"), "a request's challenge allows no card");
    d.forgive();
    assert!(d.broker.pending().len() == 1 && d.ran().is_empty() && !wait.is_finished());

    // The card is another one now.
    let header = d.step_up.header(&d.asks_card("allowOnce").await);
    assert!(d.broker.resolve("r-1", ApprovalDecision::Deny { reason: None }, kagent_core::permission::ApprovalVia::Click));
    wait.await.unwrap();
    let wait = d.card_up(ApprovalRequest { input: json!({"upgrade": true, "purge": true}), ..card() }).await;
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", allow).await.code(), (403, "step_up_mismatch"));
    d.forgive();
    assert!(d.broker.resolve("r-1", ApprovalDecision::Deny { reason: None }, kagent_core::permission::ApprovalVia::Click));
    wait.await.unwrap();

    // The right one; what it allowed is the card, once.
    let wait = d.card_up(card()).await;
    let header = d.step_up.header(&d.asks_card("allowOnce").await);
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", allow).await.0, 204);
    let (decision, _, by) = wait.await.unwrap();
    assert_eq!((decision, by.map(|b| (b.device, b.step_up))), (ApprovalDecision::AllowOnce, Some((PHONE.to_string(), true))));
    let given: Vec<Value> = d.step_ups().into_iter().filter(|n| n["given"] == true).collect();
    assert_eq!((given.len(), &given[0]["subject"], &given[0]["tool"]), (1, &json!("r-1"), &json!("package")));

    // Answered meanwhile, by the window, which needs nothing.
    let wait = d.card_up(card()).await;
    let header = d.step_up.header(&d.asks_card("allowOnce").await);
    assert_eq!(d.send(&[("authorization", &auth(OWNER))], "POST", "/api/approvals/r-1", allow).await.0, 204);
    assert_eq!(wait.await.unwrap().2, None);
    assert_eq!(d.phone(Some(&header), "POST", "/api/approvals/r-1", allow).await.code(), (404, "not_found"));

    // A no, and an ordinary card, need none.
    let wait = d.card_up(card()).await;
    assert_eq!(d.phone(None, "POST", "/api/approvals/r-1", r#"{"decision":"deny"}"#).await.0, 204);
    assert_eq!(wait.await.unwrap().0, ApprovalDecision::Deny { reason: None });
    let wait = d.card_up(ApprovalRequest { privileged: false, ..card() }).await;
    assert_eq!(d.phone(None, "POST", "/api/approvals/r-1", allow).await.0, 204);
    assert_eq!(wait.await.unwrap().2.map(|b| b.step_up), Some(false));
}
