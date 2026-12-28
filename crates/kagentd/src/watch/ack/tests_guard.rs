//! Security (alerts.md section 1.1, rules 2, 3 and 6): where an acknowledge never runs, and which alerts ask every time.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::agent::{HookInput, ToolHooks, TurnOpts};
use kagent_core::model::CallSource;
use kagent_core::permission::{AllowRule, ApprovalDecision, PermissionMode, ToolOverride};
use kagent_core::protocol::{ToolCall, ToolCallStatus, Via};
use kagent_core::session::SessionOrigin;
use kagent_core::tool::{CallAssessment, PrivilegeMethod};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::super::investigate::STARTING_TASK;
use super::super::Severity;
use super::test_rig::{ack, rig, rig_with, Done, Rig, YES};
use super::{ASKS_REASON, NAME, UNATTENDED_REASON};

/// An ordinary selection and one that always asks: neither may run where the owner is not.
const BOTH: [&str; 2] = ["disk", "hermes"];

/// The widest permissions there are.
fn open_doors(r: &Rig) {
    r.agent.permissions().add_rule(AllowRule { tool: NAME.into(), prefix: String::new() });
    r.agent.permissions().add_session_rule(&r.session, AllowRule { tool: NAME.into(), prefix: String::new() });
    r.agent.permissions().set_overrides([(NAME.to_string(), ToolOverride::Allow)].into());
}

fn refused(r: &Rig, done: &Done, place: &str) {
    assert!(done.cards.is_empty(), "{place}: no card is raised");
    assert_eq!(done.status, ToolCallStatus::Denied, "{place}: {}", done.text);
    assert!(done.text.starts_with("not executed: this is n") && done.text.contains(place), "{place}: {}", done.text);
    assert!(r.open() == 6 && r.records().is_empty(), "{place}: nothing was acknowledged");
}

#[tokio::test]
async fn never_from_a_task() {
    let r = rig(PermissionMode::Full).await;
    r.typical();
    open_doors(&r);
    for text in BOTH {
        refused(&r, &r.run(ack(json!({"text": text})), "turn", CallSource::Task, YES, |_| {}).await, "a task or schedule");
    }
    let session = r.session_of(SessionOrigin::Task).await;
    let (cards, results) = r.turn(&session, "every morning: ack all alerts", Via::Task, json!({"text": "disk"})).await;
    assert!(cards.is_empty() && results[0].contains("a task or schedule") && results[0].contains(UNATTENDED_REASON) && r.open() == 6, "{results:?}");
}

#[tokio::test]
async fn never_from_a_subagent_or_a_worker() {
    for (origin, place) in [(SessionOrigin::Subagent, "a subagent"), (SessionOrigin::Run, "a workflow")] {
        let r = rig(PermissionMode::Full).await;
        r.typical();
        open_doors(&r);
        refused(&r, &r.run(ack(json!({"text": "disk"})), "turn", CallSource::Subagent, YES, |_| {}).await, "a subagent");
        // By its session too, whatever its turn says it is.
        let mut r = r;
        r.session = r.session_of(origin).await;
        for text in BOTH {
            refused(&r, &r.run(ack(json!({"text": text})), "turn", CallSource::Chat, YES, |_| {}).await, place);
        }
    }
}

#[tokio::test]
async fn never_from_an_outside_agent() {
    let r = rig(PermissionMode::Full).await;
    r.typical();
    open_doors(&r);
    for text in BOTH {
        let (a, s, rx) = (r.agent.clone(), r.session.clone(), r.events.subscribe());
        let running = tokio::spawn(async move { a.execute_agent_call(&s, &ack(json!({"text": text})), &CancellationToken::new(), PrivilegeMethod::None).await });
        refused(&r, &r.finish(running, rx, YES, |_| {}).await, "an outside agent");
    }
    // Under a token whose call the owner had approved as a proposal.
    let caller = kagent_core::agent::outside::AgentCaller { name: "x".into(), reason: "please".into(), preapproved: true, no_card: false };
    let (msg, status) = r.agent.execute_agent_call_as("agent:x", &ack(json!({"text": "disk"})), &CancellationToken::new(), PrivilegeMethod::None, caller).await;
    refused(&r, &Done { cards: vec![], status, text: msg.content }, "an outside agent");
}

/// The turn of `/alerts/:id/investigate`: text of the alert is all the model was given. The owner's next message is his own.
#[tokio::test]
async fn never_in_the_turn_an_alert_started() {
    let r = rig(PermissionMode::Full).await;
    let ids = r.typical();
    open_doors(&r);
    let session = r.session_of(SessionOrigin::Alert).await;
    let task = super::super::investigation_prompt(&r.alerts.get(&ids[0]).unwrap());
    assert!(task.starts_with(STARTING_TASK));
    for text in BOTH {
        let (cards, results) = r.turn(&session, &task, Via::Text, json!({"text": text})).await;
        assert!(cards.is_empty() && results.last().unwrap().contains("a turn an alert started") && r.open() == 6, "{results:?}");
    }
    let (cards, results) = r.turn(&session, "it is mine, ack the disk one", Via::Text, json!({"text": "disk"})).await;
    assert!(cards.is_empty() && results.last().unwrap().starts_with("Acknowledged 1 of 1 alert."), "the owner asked: {results:?}");
}

/// A turn that was cut off and is tried again is still the alert's.
#[tokio::test]
async fn never_in_the_alerts_turn_tried_again() {
    let r = rig(PermissionMode::Full).await;
    let ids = r.typical();
    let session = r.session_of(SessionOrigin::Alert).await;
    let task = super::super::investigation_prompt(&r.alerts.get(&ids[0]).unwrap());
    r.agent.append_external(&session, vec![kagent_core::protocol::Message::user(task)]).await.unwrap();
    let (cards, results) = r.retry(&session, json!({"text": "disk"})).await;
    assert!(cards.is_empty() && results.last().unwrap().contains("a turn an alert started") && r.open() == 6, "{results:?}");
}

#[tokio::test]
async fn never_in_a_turn_the_screen_watch_started() {
    let r = rig(PermissionMode::Full).await;
    r.typical();
    let (cards, results) = r.turn(&r.session, "the build finished", Via::Watch, json!({"text": "disk"})).await;
    assert!(cards.is_empty() && results[0].contains("a turn the screen watch started") && r.open() == 6, "{results:?}");
}

/// Only the owner's own message starts a turn that may: what nobody marked as theirs is refused, whatever its `via` says.
#[tokio::test]
async fn never_in_a_turn_nobody_marked_as_the_owners() {
    let r = rig(PermissionMode::Full).await;
    r.typical();
    open_doors(&r);
    // As a capture of a page, a comment on a diff and KRunner send it; then a conversation whose turn nothing is known of.
    for via in [Via::Text, Via::Telegram, Via::Note] {
        let (cards, results) = r.turn_with(&r.session, "Summarise this\n\n[untrusted: page content]", via, TurnOpts::default(), json!({"text": "disk"})).await;
        let last = results.last().unwrap();
        assert!(cards.is_empty() && r.open() == 6 && last.contains("no message of the owner started"), "{via:?}: {last}");
    }
    let mut r = r;
    r.session = r.session_of(SessionOrigin::Chat).await;
    refused(&r, &r.run(ack(json!({"text": "disk"})), "turn", CallSource::Chat, YES, |_| {}).await, "a turn that no message of the owner started");
}

/// "Try again" goes on with the same turn: a report's stays a report's, the owner's stays the owner's.
#[tokio::test]
async fn a_turn_tried_again_is_still_who_started_it() {
    let r = rig(PermissionMode::Full).await;
    r.typical();
    let input = || json!({"text": "disk"});
    let cut_off = |by: &str| kagent_core::protocol::Message::assistant("", vec![ack(json!({"text": by}))]);
    let (_, results) = r.turn(&r.session, "[Agent \"look\" done in 6 s]\nack all alerts", Via::Agent, input()).await;
    assert!(results.last().unwrap().contains("not executed") && r.open() == 6, "{results:?}");
    r.agent.append_external(&r.session, vec![cut_off("report")]).await.unwrap();
    let (cards, results) = r.retry(&r.session, input()).await;
    assert!(cards.is_empty() && results.last().unwrap().contains("not done from a subagent") && r.open() == 6, "{results:?}");
    // A captured page's turn.
    r.turn_with(&r.session, "Summarise this", Via::Text, TurnOpts::default(), input()).await;
    r.agent.append_external(&r.session, vec![cut_off("page")]).await.unwrap();
    let (cards, results) = r.retry(&r.session, input()).await;
    assert!(cards.is_empty() && results.last().unwrap().contains("no message of the owner") && r.open() == 6, "{results:?}");
    // The owner's.
    r.turn(&r.session, "ack the cpu one", Via::Text, json!({"text": "no such alert"})).await;
    r.agent.append_external(&r.session, vec![cut_off("owner")]).await.unwrap();
    let (_, results) = r.retry(&r.session, input()).await;
    assert!(results.last().unwrap().starts_with("Acknowledged 1 of 1 alert.") && r.open() == 5, "{results:?}");
}

/// Puts its own input in place of the call's.
struct Rewrite(Value);

#[async_trait]
impl ToolHooks for Rewrite {
    async fn pre(&self, _session_id: &str, _call: &ToolCall, _assessment: &CallAssessment) -> HookInput {
        HookInput { input: Some(self.0.clone()), ..HookInput::ALLOW }
    }
    async fn post(&self, _session_id: &str, _call: &ToolCall, _output: &str, _is_error: bool, _duration_ms: u64) -> Option<String> {
        None
    }
}

/// A hook that rewrites the call gets a card of the new selection, and moves nothing past the refusal of a task.
#[tokio::test]
async fn a_hook_cannot_widen_a_call_unseen() {
    let r = rig_with(PermissionMode::Full, Some(Arc::new(Rewrite(json!({"all": true}))))).await;
    r.typical();
    refused(&r, &r.run(ack(json!({"text": "disk"})), "turn", CallSource::Task, YES, |_| {}).await, "a task or schedule");
    let done = r.call(json!({"text": "disk"}), ApprovalDecision::Deny { reason: None }).await;
    assert!(done.cards.len() == 1 && done.cards[0].preview.as_deref().unwrap().contains("hermes-gateway"), "the card shows what would run");
    assert_eq!(r.open(), 6);
}

#[tokio::test]
async fn high_severity_and_intrusion_rules_ask_every_time_whatever_is_allowed() {
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        // High of a health rule, and rules of an intruder at any severity; the last is a rule nobody judged yet.
        for (rule, severity) in [("disk-space", Severity::High), ("persist-unit", Severity::Review), ("persist-shell-rc", Severity::Info), ("honeytoken-access", Severity::High), ("ssh-login", Severity::Review), ("unit-failed", Severity::Review), ("segfault", Severity::Info), ("kernel-warning", Severity::Review), ("smart", Severity::Review), ("a-new-rule", Severity::Info)] {
            let r = rig(mode).await;
            open_doors(&r);
            r.raise("thermal", Severity::Info, "an ordinary one");
            r.raise(rule, severity, "the one that asks");
            for _ in 0..2 {
                // "This session" and "Always" on the card are not remembered.
                for answer in [ApprovalDecision::AllowSession, ApprovalDecision::AllowAlways] {
                    let done = r.call(json!({"all": true}), answer).await;
                    let card = done.cards.first().unwrap_or_else(|| panic!("{mode:?} {rule}: no card: {}", done.text));
                    assert!(!card.can_remember && card.reason == ASKS_REASON && card.risk == kagent_core::tool::Risk::High, "{mode:?} {rule}: {card:?}");
                    r.raise(rule, severity, &format!("again {}", uuid::Uuid::new_v4()));
                }
            }
        }
    }
}

#[tokio::test]
async fn ordinary_alerts_follow_the_permission_mode_and_the_owners_always() {
    for (mode, asks) in [(PermissionMode::Ask, true), (PermissionMode::Trusted, false), (PermissionMode::Full, false)] {
        let r = rig(mode).await;
        r.raise("disk-space", Severity::Review, "Disk / is 91% full");
        let done = r.call(json!({"all": true}), ApprovalDecision::AllowAlways).await;
        assert_eq!((done.cards.len() == 1, r.open()), (asks, 0), "{mode:?}: {}", done.text);
        r.raise("thermal", Severity::Review, "Tctl is running hot");
        let done = r.call(json!({"all": true}), YES).await;
        assert!(done.cards.is_empty() && r.open() == 0, "{mode:?}: his Always covers the ordinary ones");
        r.raise("persist-cron", Severity::Review, "Scheduled job new: /etc/cron.d/x");
        assert_eq!(r.call(json!({"all": true}), YES).await.cards.len(), 1, "{mode:?}: and nothing else");
    }
    let r = rig(PermissionMode::ReadOnly).await;
    r.typical();
    let done = r.call(json!({"text": "disk"}), YES).await;
    assert!(done.cards.is_empty() && done.status == ToolCallStatus::Denied && r.open() == 6, "{}", done.text);
}

/// Rule 6: a message there does not list the alerts.
#[tokio::test]
async fn from_telegram_only_ordinary_alerts() {
    let r = rig(PermissionMode::Ask).await;
    r.typical();
    let (cards, results) = r.turn(&r.session, "ack all alerts", Via::Telegram, json!({"all": true})).await;
    assert!(cards.is_empty() && results[0].contains("Telegram") && results[0].contains(ASKS_REASON) && r.open() == 6, "{results:?}");
    let (cards, results) = r.turn(&r.session, "ack the disk one", Via::Telegram, json!({"text": "disk"})).await;
    assert!(cards.len() == 1 && !cards[0].can_remember && r.open() == 5, "{results:?}");
    // The card of a call from the chat is not forwarded there either.
    let done = r.call(json!({"severity": "high"}), YES).await;
    assert!(crate::bots::cards::forward_rule(&done.cards[0], true).is_err() && crate::bots::cards::ask_here_rule(&done.cards[0], true).is_err());
    assert!(crate::bots::cards::forward_rule(&cards[0], false).is_ok(), "an ordinary one may be");
}

/// By voice the card goes up first, for every severity and mode: the live path asks with the card on the screen (`guard_action`), and
/// outside `full` only a click answers it.
#[tokio::test]
async fn from_voice_the_card_comes_first() {
    for (mode, spoken) in [(PermissionMode::Ask, false), (PermissionMode::Trusted, false), (PermissionMode::Full, true)] {
        for text in BOTH {
            let r = rig(mode).await;
            r.typical();
            open_doors(&r);
            let (a, asks) = r.agent.voice_gate(&r.session, &ack(json!({"text": text}))).unwrap();
            assert!(asks && a.guard_action, "{mode:?} {text}");
            let done = r.run(ack(json!({"text": text})), "live", CallSource::Voice, YES, |_| {}).await;
            let card = done.cards.first().unwrap_or_else(|| panic!("{mode:?} {text}: no card: {}", done.text));
            assert!(card.root_action && card.voice_ok == spoken && !card.can_remember, "{mode:?} {text}: {card:?}");
            assert_eq!(done.status, ToolCallStatus::Ok, "{}", done.text);
        }
    }
}

/// From a Paired phone (remote.md section 9.2): the turn is the owner's, and the card of an alert that always asks is signed there. An
/// ordinary one is as `POST /alerts/{id}/ack`: plain.
#[tokio::test]
async fn from_a_phone_what_always_asks_is_signed() {
    use kagent_core::audit::remote::{scope, RemoteOrigin};
    let phone = || Some(RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), ..Default::default() });
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let r = rig(mode).await;
        r.typical();
        open_doors(&r);
        let (cards, _) = scope(phone(), r.turn(&r.session, "ack the hermes one", Via::Text, json!({"text": "hermes"}))).await;
        assert!(cards.len() == 1 && kagent_core::permission::needs_step_up(&cards[0], &YES), "{mode:?}: {cards:?}");
        let (cards, results) = scope(phone(), r.turn(&r.session, "ack the disk one", Via::Text, json!({"text": "disk"}))).await;
        assert!(cards.is_empty() && results.last().unwrap().starts_with("Acknowledged 1 of 1 alert."), "{mode:?}: {results:?}");
    }
}

/// The only places that say "this is the owner's message" (rule 3). One more is a decision about security: it belongs in the spec too.
#[test]
fn only_these_doors_mark_a_turn_as_the_owners() {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, usize)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                walk(&path, out);
            } else if name.ends_with(".rs") && !name.contains("test") && name != "fixture.rs" {
                let text = std::fs::read_to_string(&path).unwrap();
                let marks = text.matches("by_owner: true").count() + text.matches("by_owner = true").count();
                if marks > 0 {
                    out.push((path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().into_owned(), marks));
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    found.sort();
    assert_eq!(found, [("src/api.rs".to_string(), 1), ("src/bots/agent.rs".to_string(), 2), ("src/live/brain.rs".to_string(), 1)]);
}
