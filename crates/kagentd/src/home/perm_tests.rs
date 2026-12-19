//! Sensitive actions (home-assistant.md section 6.2) in the REAL agent: they ask every time in every mode, `full` included, past an
//! "Always" rule and an override `allow`, and are refused before anything is asked where no owner can answer.

use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::permission::{AllowRule, PermissionMode};
use kagent_core::protocol::{ToolCallStatus, Via};
use kagent_core::tool::{PrivilegeMethod, Tool};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::agent_tests::{act, world, Answer};
use super::tool::SENSITIVE_REASON;

fn always() -> Vec<AllowRule> {
    vec![AllowRule { tool: "home".into(), prefix: String::new() }]
}

#[tokio::test]
async fn a_lock_asks_every_time_in_every_mode_past_any_rule() {
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let w = world(true, mode, always()).await;
        w.agent.permissions().set_overrides([("home".to_string(), kagent_core::permission::ToolOverride::Allow)].into());
        for (i, (ids, command)) in [(vec!["lock.front_door"], "unlock"), (vec!["alarm_control_panel.home"], "disarm"), (vec!["cover.garage"], "open"), (vec!["cover.blind", "cover.garage"], "close")].into_iter().enumerate() {
            let (card, status, text) = w.call(act(&format!("c{i}"), &ids, command), "turn", Answer::Click(false)).await;
            let card = card.unwrap_or_else(|| panic!("{mode:?} {ids:?}: no card ({text})"));
            assert!(!card.can_remember, "{mode:?} {ids:?}: never an Always");
            assert_eq!(card.reason, SENSITIVE_REASON, "{mode:?}");
            assert_eq!(status, ToolCallStatus::Denied);
        }
        assert!(w.posts().is_empty(), "{mode:?}: nothing ran without the owner's yes");
        // The owner's yes runs it, and the card says what it is.
        let (card, status, text) = w.call(act("yes", &["lock.front_door"], "unlock"), "turn", Answer::Click(true)).await;
        assert_eq!(card.unwrap().summary, r#"Home Assistant: unlock the lock lock.front_door named "Front door""#);
        assert_eq!(status, ToolCallStatus::Ok, "{text}");
        assert_eq!(w.posts(), [r#"lock/unlock {"entity_id":"lock.front_door"}"#]);
    }
}

#[tokio::test]
async fn an_ordinary_action_follows_the_mode_and_a_plain_blind_is_not_sensitive() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    for (i, (id, command)) in [("light.kitchen", "turn_on"), ("cover.blind", "close")].into_iter().enumerate() {
        let (card, status, text) = w.call(act(&format!("c{i}"), &[id], command), "turn", Answer::Click(false)).await;
        assert!(card.is_none() && status == ToolCallStatus::Ok, "{id}: {text}");
    }
    let w = world(true, PermissionMode::Ask, always()).await;
    let (card, status, _) = w.call(act("c", &["light.kitchen"], "turn_on"), "turn", Answer::Click(false)).await;
    assert!(card.is_none() && status == ToolCallStatus::Ok, "a remembered rule covers an ordinary action");
}

#[tokio::test]
async fn from_voice_it_is_asked_and_a_spoken_yes_is_enough_in_full() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    let (_, gate) = w.agent.voice_gate(&w.session, &act("v0", &["lock.front_door"], "lock")).expect("a gate");
    assert!(gate, "the live path asks out loud");
    let (card, status, text) = w.call(act("v1", &["lock.front_door"], "lock"), "live", Answer::Spoken).await;
    let card = card.expect("a card");
    assert!(!card.root_action && !card.click_only, "a plain card: the spoken yes answers it");
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    let (_, gate) = w.agent.voice_gate(&w.session, &act("v2", &["light.kitchen"], "turn_off")).unwrap();
    assert!(!gate, "an ordinary action in full is not asked");
}

#[tokio::test]
async fn nothing_sensitive_runs_where_nobody_is_there() {
    let w = world(true, PermissionMode::Full, always()).await;
    let refused = |text: &str| text.starts_with("not executed: this is never done from") && text.contains("nobody is there to confirm it");
    // An outside agent.
    let (card, status, text) = {
        let mut rx = w.events.subscribe();
        let (a, s) = (w.agent.clone(), w.session.clone());
        let running = tokio::spawn(async move { a.execute_agent_call(&s, &act("o1", &["lock.front_door"], "unlock"), &CancellationToken::new(), PrivilegeMethod::None).await });
        w.answer_while(running, &mut rx, Answer::Click(true)).await
    };
    assert!(card.is_none() && status == ToolCallStatus::Denied && refused(&text) && text.contains("an outside agent"), "{text}");
    // A task and a subagent (the source of the turn).
    for (source, place) in [(CallSource::Task, "a task or schedule"), (CallSource::Subagent, "a subagent")] {
        let (a, s) = (w.agent.clone(), w.session.clone());
        let (msg, status) = CALL_SOURCE.scope(source, async move { a.execute_call(&s, "turn", &act("t1", &["cover.garage"], "open"), &CancellationToken::new(), PrivilegeMethod::None).await }).await;
        assert!(status == ToolCallStatus::Denied && refused(&msg.content) && msg.content.contains(place), "{source:?}: {}", msg.content);
        // An ordinary action of the same unattended turn is refused too, while the owner has not listed the device (security review,
        // finding 3; marks_tests.rs has the list).
        let (a, s) = (w.agent.clone(), w.session.clone());
        let (msg, status) = CALL_SOURCE.scope(source, async move { a.execute_call(&s, "turn", &act("t2", &["light.kitchen"], "toggle"), &CancellationToken::new(), PrivilegeMethod::None).await }).await;
        assert!(status == ToolCallStatus::Denied && msg.content.contains("unless the owner allowed it"), "{}", msg.content);
    }
    // Telegram: a turn of the owner's message there.
    let (cards, results) = w.turn(Via::Telegram, vec![act("g1", &["alarm_control_panel.home"], "disarm")], Answer::Click(true)).await;
    assert!(cards.is_empty() && results.last().is_some_and(|r| refused(r) && r.contains("Telegram")), "{results:?}");
    assert!(w.posts().is_empty(), "nothing ran from there: {:?}", w.posts());
}

#[tokio::test]
async fn a_cover_that_became_a_garage_door_after_its_card_is_refused() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    let tool = super::tool::HomeTool::new(w.r.home.clone());
    let input = json!({"action": "act", "entity_ids": ["cover.blind"], "command": "open"});
    tool.prime(&input).await;
    assert!(!tool.assess(&input).owner_only, "a blind is ordinary");
    w.r.m.lock().unwrap().add("cover.blind", "closed", json!({"friendly_name": "Blind", "device_class": "garage"}));
    let out = tool.call(input.clone(), super::tool_tests::ctx()).await.unwrap();
    assert!(out.is_error && out.content.contains("the device changed since you were asked"), "{}", out.content);
    assert!(w.posts().is_empty());
    // Never read: a cover counts as sensitive (its class is unknown).
    let fresh = super::tool::HomeTool::new(w.r.home.clone());
    assert!(fresh.assess(&json!({"action": "act", "entity_ids": ["cover.attic"], "command": "open"})).owner_only);
}
