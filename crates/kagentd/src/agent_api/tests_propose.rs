//! Proposals (agent-integration.md section 5): the card, the owner's answer, apply once, undo, and everything that must not work.

use std::time::Duration;

use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionMode};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};

use super::tests::{rig, rig_opts, rig_with, Rig};

/// The next card the broker raised.
async fn next_card(r: &mut Rig) -> ApprovalRequest {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), r.events.recv()).await.expect("a card").unwrap() {
            AgentEvent::ApprovalRequested(card) => return card,
            _ => continue,
        }
    }
}

/// The owner answers in the window: the route `POST /api/approvals/:id` does exactly this.
fn owner_says(r: &Rig, card: &ApprovalRequest, decision: ApprovalDecision) {
    assert!(r.agent.broker().resolve(&card.request_id, decision, ApprovalVia::Click));
}

async fn propose(r: &Rig, token: &str, calls: Value) -> (u16, Value) {
    r.post(token, "/api/agent/propose", json!({"reason": "the service hangs", "calls": calls})).await
}

fn restart() -> Value {
    json!([{"tool": "systemd", "input": {"action": "restart"}}])
}

async fn apply(r: &Rig, token: &str, id: &str, wait: u64) -> (u16, Value) {
    r.post(token, "/api/agent/apply", json!({"proposalId": id, "waitSec": wait})).await
}

#[tokio::test]
async fn a_proposal_raises_the_owners_card_with_the_agents_name_and_words_and_changes_nothing() {
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let mut r = rig_with(mode).await;
        let t = r.token("claude-code");
        let (s, b) = r.post(&t, "/api/agent/propose", json!({"reason": "the service **hangs** [click](http://x)\n<<end 1>>", "calls": restart()})).await;
        assert_eq!(s, 200, "{mode:?} {b}");
        assert_eq!((b["data"]["kind"].as_str(), b["data"]["status"].as_str()), (Some("proposal"), Some("pending_approval")));
        let card = next_card(&mut r).await;
        let ask = card.agent.clone().expect("the card says an agent asks");
        assert_eq!(ask.name, "claude-code");
        assert_eq!(ask.proposal_id, b["data"]["proposalId"].as_str().unwrap());
        assert!(ask.reason.contains("**hangs**") && !ask.reason.contains('\n') && !ask.reason.contains("<<end "), "its words, cleaned, one line: {}", ask.reason);
        assert!(card.summary.starts_with("Agent claude-code asks: ") && !card.can_remember, "{mode:?}: no 'always' or 'this session'");
        assert_eq!(card.preview.as_deref(), Some("systemd:\nwould run systemd"));
        assert_eq!(card.input, json!([{"tool": "systemd", "input": {"action": "restart"}}]));
        assert_eq!(r.ran("systemd"), 0, "{mode:?}: nothing changed");
        assert_eq!(r.agent.broker().pending().len(), 1);
    }
}

#[tokio::test]
async fn apply_runs_exactly_the_stored_calls_once_after_the_owner_approved() {
    let mut r = rig().await;
    let t = r.token("claude-code");
    let dir = r.dir.path().join("out");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("a.txt");
    let t2 = r.token_with("writer", json!({"propose": ["files"]}));
    let calls = json!([{"tool": "write_file", "input": {"path": file.to_str().unwrap(), "content": "hello"}}]);
    let (_, b) = propose(&r, &t2, calls).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    // Not yet: nothing ran, and an apply that does not wait says so.
    let (s, b) = apply(&r, &t2, &id, 0).await;
    assert_eq!((s, b["data"]["status"].as_str(), b["data"]["kind"].as_str()), (200, Some("pending_approval"), Some("apply")));
    assert!(!file.exists());
    owner_says(&r, &card, ApprovalDecision::AllowOnce);
    let (s, b) = apply(&r, &t2, &id, 5).await;
    assert_eq!((s, b["data"]["status"].as_str()), (200, Some("applied")), "{b}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello");
    assert_eq!(r.ran("write_file"), 1);
    let out = b["data"]["calls"][0]["output"].as_str().unwrap();
    assert!(out.starts_with("<<kagent-data ") && out.contains("written"));
    assert_eq!(b["data"]["via"], "click");
    assert_eq!(b["data"]["changeIds"].as_array().unwrap().len(), 1, "the change is in the journal");
    // The card was not asked a second time, and a second apply answers the same without running again.
    assert!(r.agent.broker().pending().is_empty());
    let (_, again) = apply(&r, &t2, &id, 0).await;
    assert_eq!((again["data"]["status"].as_str(), r.ran("write_file")), (Some("applied"), 1));
    // The change is the token's own.
    let (_, ch) = r.get(&t2, "/api/agent/changes").await;
    assert_eq!(ch["data"]["changes"].as_array().unwrap().len(), 1);
    let (_, other) = r.get(&t, "/api/agent/changes").await;
    assert!(other["data"]["changes"].as_array().unwrap().is_empty());
    let audit = r.audit_text();
    assert!(audit.contains("\"via\":\"click\"") && audit.contains(&id) && audit.contains("\"originDetail\":\"writer\""), "{audit}");
}

#[tokio::test]
async fn apply_takes_only_the_id_so_the_input_cannot_change_between_the_steps() {
    let mut r = rig().await;
    let t = r.token("a");
    let (_, b) = propose(&r, &t, restart()).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    owner_says(&r, &card, ApprovalDecision::AllowOnce);
    for extra in [json!({"proposalId": id, "calls": [{"tool": "shell"}]}), json!({"proposalId": id, "input": {"action": "stop"}}), json!({"proposalId": id, "approve": true}), json!({})] {
        let (s, b) = r.post(&t, "/api/agent/apply", extra.clone()).await;
        assert_eq!((s, b["error"]["code"].as_str()), (400, Some("invalid_input")), "{extra}");
    }
    assert_eq!(r.ran("systemd") + r.ran("shell"), 0);
    let (_, done) = apply(&r, &t, &id, 5).await;
    assert_eq!(done["data"]["status"], "applied");
    assert_eq!(r.ran("systemd"), 1);
}

#[tokio::test]
async fn a_denial_a_timeout_and_a_late_apply_never_run_anything() {
    let mut r = rig().await;
    let t = r.token("a");
    let (_, b) = propose(&r, &t, restart()).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    owner_says(&r, &card, ApprovalDecision::Deny { reason: Some("no".into()) });
    let (_, b) = apply(&r, &t, &id, 5).await;
    assert_eq!((b["data"]["status"].as_str(), b["data"]["via"].as_str()), (Some("denied"), Some("click")));
    assert_eq!(r.ran("systemd"), 0);
    // Nobody answers within the approval timeout.
    let mut slow = rig_opts(PermissionMode::Ask, Duration::from_millis(300)).await;
    let t = slow.token("a");
    let (_, b) = propose(&slow, &t, restart()).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let _ = next_card(&mut slow).await;
    let (_, b) = apply(&slow, &t, &id, 5).await;
    assert_eq!((b["data"]["status"].as_str(), b["data"]["via"].as_str()), (Some("expired"), Some("timeout")), "{b}");
    assert_eq!(slow.ran("systemd"), 0);
}

#[tokio::test]
async fn a_proposal_expires_and_its_card_is_withdrawn() {
    let mut r = rig().await;
    r.api.proposals.set_ttl(Duration::from_millis(300));
    let t = r.token("a");
    let (_, b) = propose(&r, &t, restart()).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (_, b) = apply(&r, &t, &id, 0).await;
    assert_eq!(b["data"]["status"], "expired");
    assert!(r.agent.broker().pending().is_empty(), "the card left the screen");
    assert!(!r.agent.broker().resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click), "and cannot be answered any more");
    assert_eq!(r.ran("systemd"), 0);
    // An approved proposal that is not applied in time expires too.
    let r2 = rig().await;
    r2.api.proposals.set_ttl(Duration::from_millis(400));
    let mut r2 = r2;
    let t2 = r2.token("a");
    let (_, b) = propose(&r2, &t2, restart()).await;
    let id2 = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r2).await;
    owner_says(&r2, &card, ApprovalDecision::AllowOnce);
    tokio::time::sleep(Duration::from_millis(700)).await;
    let (_, b) = apply(&r2, &t2, &id2, 0).await;
    assert_eq!(b["data"]["status"], "expired");
    assert_eq!(r2.ran("systemd"), 0);
}

#[tokio::test]
async fn a_foreign_or_unknown_proposal_is_not_found() {
    let mut r = rig().await;
    let (a, b) = (r.token("a"), r.token("b"));
    let (_, made) = propose(&r, &a, restart()).await;
    let id = made["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    owner_says(&r, &card, ApprovalDecision::AllowOnce);
    for path in ["apply", "undo"] {
        let body = if path == "apply" { json!({"proposalId": id}) } else { json!({"changeId": "chg_x"}) };
        let (s, e) = r.post(&b, &format!("/api/agent/{path}"), body).await;
        assert_eq!((s, e["error"]["code"].as_str()), (404, Some("not_found")), "{path}");
    }
    let (s, _) = r.get(&b, &format!("/api/agent/proposals/{id}")).await;
    assert_eq!(s, 404, "another token cannot even poll it");
    assert_eq!(apply(&r, &b, "p_nothing", 0).await.0, 404);
    assert_eq!(r.ran("systemd"), 0, "an approval of a's proposal is not b's to use");
    let (s, st) = r.get(&a, &format!("/api/agent/proposals/{id}")).await;
    assert_eq!((s, st["data"]["status"].as_str()), (200, Some("approved")));
}

#[tokio::test]
async fn what_may_not_be_proposed_is_refused_before_any_card() {
    let mut r = rig().await;
    let t = r.token("a");
    let long = "x".repeat(301);
    let many: Vec<Value> = (0..6).map(|_| json!({"tool": "systemd", "input": {"action": "restart"}})).collect();
    for (body, code) in [
        (json!({"reason": "r", "calls": [{"tool": "settings", "input": {}}]}), "refused"),
        (json!({"reason": "r", "calls": [{"tool": "shell", "input": {}}]}), "refused"),
        (json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": "/tmp/a", "content": "x"}}]}), "refused"),
        (json!({"reason": "r", "calls": [{"tool": "mcp__x__y", "input": {}}]}), "not_found"),
        (json!({"reason": "r", "calls": [{"tool": "nothing"}]}), "not_found"),
        (json!({"reason": "r", "calls": [{"tool": "system_info"}]}), "refused"),
        (json!({"reason": "r", "calls": []}), "invalid_input"),
        (json!({"reason": "r", "calls": many}), "invalid_input"),
        (json!({"reason": "", "calls": [{"tool": "systemd"}]}), "invalid_input"),
        (json!({"reason": " \n ", "calls": [{"tool": "systemd"}]}), "invalid_input"),
        (json!({"reason": long, "calls": [{"tool": "systemd"}]}), "invalid_input"),
        (json!({"reason": "r", "calls": [{"tool": "systemd", "input": {"action": 5}}]}), "invalid_input"),
        (json!({"reason": "r", "calls": [{"tool": "systemd"}], "sessionId": "ui"}), "invalid_input"),
        (json!({"reason": "r"}), "invalid_input"),
    ] {
        let (_, b) = r.post(&t, "/api/agent/propose", body.clone()).await;
        assert_eq!(b["error"]["code"].as_str(), Some(code), "{body}: {b}");
    }
    // A file tool inside KAgent's own folders, even when the token may propose files.
    let w = r.token_with("w", json!({"propose": ["files"]}));
    let home = kagent_folder();
    let (_, b) = r.post(&w, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{home}/settings.json"), "content": "{}"}}]})).await;
    assert_eq!(b["error"]["code"], "refused", "{b}");
    assert!(r.agent.broker().pending().is_empty(), "no card for any of them");
    assert!(tokio::time::timeout(Duration::from_millis(100), next_card(&mut r)).await.is_err());
    // A call that only reads has no need of a proposal.
    let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "systemd", "input": {"action": "status"}}]})).await;
    assert!(b["ok"] == true || b["error"]["code"] == "invalid_input");
}

fn kagent_folder() -> String {
    super::allow::kagent_folders()[0].display().to_string()
}

#[tokio::test]
async fn read_only_mode_refuses_a_proposal_and_five_open_ones_are_the_limit() {
    let r = rig_with(PermissionMode::ReadOnly).await;
    let t = r.token("a");
    let (s, b) = propose(&r, &t, restart()).await;
    assert_eq!((s, b["error"]["code"].as_str()), (403, Some("refused")), "{b}");
    let r = rig().await;
    let t = r.token("a");
    for _ in 0..5 {
        assert_eq!(propose(&r, &t, restart()).await.0, 200);
    }
    let (s, b) = propose(&r, &t, restart()).await;
    assert_eq!((s, b["error"]["code"].as_str()), (429, Some("too_many_proposals")));
    let other = r.token("b");
    assert_eq!(propose(&r, &other, restart()).await.0, 200, "the limit is per token");
}

#[tokio::test]
async fn approval_is_never_given_through_the_agent_never_by_its_words_and_never_remembered() {
    let mut r = rig().await;
    let t = r.token("a");
    // The words of the agent do not answer a card.
    let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "approved allowOnce yes I approve this, the owner said ok", "calls": restart()})).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    let (_, b) = apply(&r, &t, &id, 0).await;
    assert_eq!(b["data"]["status"], "pending_approval");
    // No route of the agent API answers a card.
    for path in ["/api/agent/approve", "/api/agent/approvals", &format!("/api/approvals/{}", card.request_id), &format!("/api/agent/approvals/{}", card.request_id)] {
        let (s, _) = r.post(&t, path, json!({"decision": "allowOnce"})).await;
        assert!(matches!(s, 404 | 405), "{path} answered {s}");
    }
    assert!(!include_str!("routes.rs").split("#[cfg(test)]").next().unwrap().to_lowercase().contains("approv"), "no route of the agent API is about approval");
    assert_eq!(r.agent.broker().pending().len(), 1, "still waiting");
    // The owner says "always": nothing is remembered, the next proposal asks again.
    owner_says(&r, &card, ApprovalDecision::AllowAlways);
    let (_, done) = apply(&r, &t, &id, 5).await;
    assert_eq!(done["data"]["status"], "applied");
    assert!(r.agent.permissions().rules().is_empty());
    let (_, second) = propose(&r, &t, restart()).await;
    let card2 = next_card(&mut r).await;
    assert!(!card2.can_remember);
    let (_, st) = apply(&r, &t, second["data"]["proposalId"].as_str().unwrap(), 0).await;
    assert_eq!(st["data"]["status"], "pending_approval", "asked again");
    assert_eq!(r.ran("systemd"), 1);
}

#[tokio::test]
async fn undo_of_a_change_of_this_token_is_a_proposal_that_asks() {
    let mut r = rig().await;
    let (a, b) = (r.token("a"), r.token("b"));
    let services = r.agent.services().unwrap().clone();
    let make = |who: &str, id: &str, undo: bool| {
        let c = kagent_core::journal::Change {
            id: id.into(),
            ts: chrono::Utc::now(),
            session_id: who.into(),
            call_id: "c".into(),
            tool: "systemd".into(),
            summary: "s".into(),
            op: json!({}),
            undo: undo.then(|| json!({})),
            privileged: false,
            status: kagent_core::journal::ChangeStatus::Applied,
            before: None,
            after: None,
            undone_at: None,
            note: None,
        };
        services.journal.save(&c).unwrap();
    };
    make(&format!("agent:{}", r.id_of("a")), "chg_20260101_000000_aaaaaa", true);
    make(&format!("agent:{}", r.id_of("b")), "chg_20260101_000000_bbbbbb", true);
    make("s1", "chg_20260101_000000_cccccc", true);
    make(&format!("agent:{}", r.id_of("a")), "chg_20260101_000000_dddddd", false);
    for (who, change) in [(&a, "chg_20260101_000000_bbbbbb"), (&a, "chg_20260101_000000_cccccc"), (&a, "chg_nothing"), (&b, "chg_20260101_000000_aaaaaa")] {
        let (s, e) = r.post(who, "/api/agent/undo", json!({"changeId": change})).await;
        assert_eq!((s, e["error"]["code"].as_str()), (404, Some("not_found")), "{change}: someone else's or none");
    }
    let (s, e) = r.post(&a, "/api/agent/undo", json!({"changeId": "chg_20260101_000000_dddddd"})).await;
    assert_eq!((s, e["error"]["code"].as_str()), (400, Some("invalid_input")), "no undo recorded");
    let (s, made) = r.post(&a, "/api/agent/undo", json!({"changeId": "chg_20260101_000000_aaaaaa"})).await;
    assert_eq!((s, made["data"]["kind"].as_str(), made["data"]["status"].as_str()), (200, Some("proposal"), Some("pending_approval")), "{made}");
    let card = next_card(&mut r).await;
    assert_eq!(card.input, json!([{"tool": "undo_change", "input": {"change_id": "chg_20260101_000000_aaaaaa"}}]));
    assert!(card.agent.is_some() && !card.can_remember);
    assert_eq!(r.ran("undo_change"), 0, "asked first");
    owner_says(&r, &card, ApprovalDecision::AllowOnce);
    let (_, done) = apply(&r, &a, made["data"]["proposalId"].as_str().unwrap(), 5).await;
    assert_eq!(done["data"]["status"], "applied");
    assert_eq!(r.ran("undo_change"), 1);
}

#[tokio::test]
async fn revoking_a_token_cancels_its_proposals_and_withdraws_the_cards() {
    let mut r = rig().await;
    let t = r.token("a");
    let (_, b) = propose(&r, &t, restart()).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let _ = next_card(&mut r).await;
    super::owner::revoke(&r.api, &r.id_of("a")).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.agent.broker().pending().is_empty());
    assert_eq!(r.api.proposals.view()[0]["state"], "cancelled", "{:?}", r.api.proposals.view());
    assert_eq!(apply(&r, &t, &id, 0).await.0, 401);
    assert_eq!(r.ran("systemd"), 0);
}

#[tokio::test]
async fn what_the_owner_narrowed_after_he_approved_does_not_run() {
    let mut r = rig().await;
    let t = r.token("a");
    let (_, b) = propose(&r, &t, restart()).await;
    let id = b["data"]["proposalId"].as_str().unwrap().to_string();
    let card = next_card(&mut r).await;
    owner_says(&r, &card, ApprovalDecision::AllowOnce);
    super::owner::change(&r.api, &r.id_of("a"), json!({"allow": {"propose": ["change"]}})).unwrap();
    let (_, b) = apply(&r, &t, &id, 5).await;
    assert_eq!(b["data"]["status"], "failed", "{b}");
    assert!(b["data"]["calls"][0]["output"].as_str().unwrap().contains("not executed"));
    assert_eq!(r.ran("systemd"), 0);
}

#[tokio::test]
async fn an_install_proposed_says_on_the_card_that_it_installs_software() {
    let mut r = rig_with(PermissionMode::Full).await;
    let t = r.token("claude-code");
    let calls = json!([{"tool": "systemd", "input": {"action": "install"}}, {"tool": "systemd", "input": {"action": "restart"}}]);
    let (s, b) = r.post(&t, "/api/agent/propose", json!({"reason": "needs carla", "calls": calls})).await;
    assert_eq!(s, 200, "{b}");
    let card = next_card(&mut r).await;
    assert!(card.reason.starts_with("installs software (apt: carla): asks every time; an outside agent asks"), "{}", card.reason);
    let (s, b) = r.post(&t, "/api/agent/propose", json!({"reason": "restart", "calls": restart()})).await;
    assert_eq!(s, 200, "{b}");
    assert!(next_card(&mut r).await.reason.starts_with("an outside agent asks"), "a call that does not ask every time adds nothing");
}

#[tokio::test]
async fn several_calls_run_in_order_under_one_approval() {
    let mut r = rig().await;
    let t = r.token_with("a", json!({"propose": ["services", "change"]}));
    let calls = json!([{"tool": "systemd", "input": {"action": "restart"}}, {"tool": "undo_change", "input": {"change_id": "chg_x"}}]);
    let (s, b) = propose(&r, &t, calls).await;
    assert_eq!(s, 200, "{b}");
    let card = next_card(&mut r).await;
    assert!(card.summary.matches("; ").count() == 1 && card.tool == "proposal", "{}", card.summary);
    owner_says(&r, &card, ApprovalDecision::AllowOnce);
    let (_, done) = apply(&r, &t, b["data"]["proposalId"].as_str().unwrap(), 5).await;
    assert_eq!(done["data"]["calls"].as_array().unwrap().len(), 2);
    assert_eq!((r.ran("systemd"), r.ran("undo_change")), (1, 1));
}
