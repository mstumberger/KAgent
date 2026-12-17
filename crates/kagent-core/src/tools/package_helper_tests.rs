//! The `package` tool's update and upgrade with a root helper older than this KAgent (priv-ops.md section 6.7): refused
//! before any card or spoken question, with the reinstall for the owner, never sent to the helper. Found on the owner's
//! machine on 2026-12-06: a helper of 2026-11-24 answered every confirmed `package_update` and `package_upgrade` with
//! "unknown variant", the model asked "Say confirm" again after each one, and he confirmed eight times for nothing.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::root_tests::{agent_with, run_from, FakeHelper};
use crate::permission::{ApprovalDecision, ApprovalVia, Origin, PermissionMode};
use crate::protocol::{ToolCall, ToolCallStatus};
use crate::tool::PrivilegeMethod;
use crate::tools::change::Package;

#[tokio::test]
async fn an_older_helper_is_refused_before_any_card_or_question() {
    let h = FakeHelper::new();
    h.answer("info.json", &json!({"ok": false, "op": "info", "code": "invalid_input", "message": "unknown variant `info`, expected one of `sysctl_set`, `apt`, `package`"}));
    let journal = tempfile::tempdir().unwrap();
    let services = h.services(journal.path(), Arc::new(Mutex::new(Vec::new())));
    let dir = tempfile::tempdir().unwrap();
    let (agent, events) = agent_with(dir.path(), PermissionMode::Full, vec![Arc::new(Package::new())], Some(services));
    let chat = agent.store().create("chat").await.unwrap().id;
    let click = Some((ApprovalDecision::AllowOnce, ApprovalVia::Click));
    for action in ["update", "upgrade"] {
        let call = ToolCall { id: format!("c-{action}"), name: "package".into(), input: json!({"action": action}) };
        let (card, status, text) = run_from(&agent, &events, &chat, call.clone(), Origin::Chat, click.clone()).await;
        assert!(card.is_none() && status == ToolCallStatus::Denied, "{action}: no card for a dead end: {text}");
        assert!(text.contains("older than this KAgent") && text.contains("Settings -> General -> Root"), "{action}: {text}");
        assert!(text.contains("do not call it again"), "{action}: the model stops asking: {text}");
        // Voice asks out loud only after this: the same refusal comes first.
        let why = agent.refusal_before_asking(&chat, &call, PrivilegeMethod::Sudo, Origin::Voice).await;
        assert!(why.is_some_and(|w| w.contains("older than this KAgent")), "{action}: voice is refused before the question");
    }
    let sent: Vec<_> = h.requests().into_iter().filter(|r| r["op"] != "info" && r["dryRun"] != true).collect();
    assert!(sent.is_empty(), "nothing but questions reached the helper: {sent:?}");
}

/// With `pkexec` the helper is not asked first; its "unknown variant" then says the same as the refusal above.
#[test]
fn the_helpers_unknown_variant_says_reinstall() {
    let text = crate::tools::package_upgrade::failure_text("invalid_input", "unknown variant `package_update`, expected one of `sysctl_set`, `apt`");
    assert!(text.contains("older than this KAgent") && text.contains("Settings -> General -> Root") && text.contains("do not call it again"), "{text}");
    let other = crate::tools::package_upgrade::failure_text("invalid_input", "securityOnly must be a boolean");
    assert_eq!(other, "refused by the root helper (invalid_input): securityOnly must be a boolean");
}
