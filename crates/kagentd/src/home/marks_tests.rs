//! Finding 3 of the security review (home-assistant.md sections 6.4 and 6.5): a device the owner marks sensitive is treated like a lock,
//! and an ordinary action runs from a place nobody watches (a task, a workflow, a subagent, an outside agent) only on a device the owner
//! listed for that. Telegram, where the owner writes, keeps its normal asking.

use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::{ToolCallStatus, Via};
use kagent_core::tool::PrivilegeMethod;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::agent_tests::{act, world, Answer, World};
use super::settings::HomeSection;

fn set(w: &World, home: serde_json::Value) {
    w.r.settings.write().unwrap().patch(json!({ "home": home })).unwrap();
}

async fn from(w: &World, source: CallSource, id: &str, ids: &[&str], command: &str) -> (ToolCallStatus, String) {
    let (a, s, call) = (w.agent.clone(), w.session.clone(), act(id, ids, command));
    let (msg, status) = CALL_SOURCE.scope(source, async move { a.execute_call(&s, "turn", &call, &CancellationToken::new(), PrivilegeMethod::None).await }).await;
    (status, msg.content)
}

#[tokio::test]
async fn a_device_the_owner_marks_is_treated_like_a_lock() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    w.r.m.lock().unwrap().add("switch.garage_relay", "off", json!({"friendly_name": "Garage relay"}));
    set(&w, json!({"sensitive": ["switch.garage_relay"], "unattended": []}));
    let (card, status, text) = w.call(act("m1", &["switch.garage_relay"], "turn_on"), "turn", Answer::Click(false)).await;
    let card = card.unwrap_or_else(|| panic!("full: a marked device asks ({text})"));
    assert!(!card.can_remember && status == ToolCallStatus::Denied);
    let (status, text) = from(&w, CallSource::Task, "m2", &["switch.garage_relay"], "turn_on").await;
    assert!(status == ToolCallStatus::Denied && text.contains("nobody is there to confirm it"), "{text}");
    let (_, status, _) = w.call(act("m3", &["light.kitchen"], "turn_on"), "turn", Answer::Click(false)).await;
    assert_eq!(status, ToolCallStatus::Ok, "an unmarked device follows the mode");
    assert_eq!(w.posts(), [r#"light/turn_on {"entity_id":"light.kitchen"}"#]);
}

#[tokio::test]
async fn an_ordinary_action_runs_unattended_only_on_the_owners_list() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    for (source, place) in [(CallSource::Task, "a task or schedule"), (CallSource::Subagent, "a subagent")] {
        let (status, text) = from(&w, source, "u1", &["light.kitchen"], "turn_on").await;
        assert!(status == ToolCallStatus::Denied && text.contains(place) && text.contains("Settings -> Home Assistant"), "{source:?}: {text}");
    }
    let (a, s) = (w.agent.clone(), w.session.clone());
    let (msg, status) = a.execute_agent_call(&s, &act("u2", &["light.kitchen"], "turn_on"), &CancellationToken::new(), PrivilegeMethod::None).await;
    assert!(status == ToolCallStatus::Denied && msg.content.contains("an outside agent"), "{}", msg.content);
    assert!(w.posts().is_empty(), "nothing ran unattended");
    set(&w, json!({"unattended": ["light.kitchen"]}));
    let (status, text) = from(&w, CallSource::Task, "u3", &["light.kitchen"], "turn_on").await;
    assert_eq!(status, ToolCallStatus::Ok, "listed: a task may switch it ({text})");
    let (status, _) = from(&w, CallSource::Task, "u4", &["light.kitchen", "light.living_room"], "turn_off").await;
    assert_eq!(status, ToolCallStatus::Denied, "every device of the call must be listed");
    // Telegram is the owner writing: an ordinary device keeps its normal asking.
    let (_, results) = w.turn(Via::Telegram, vec![act("t1", &["light.living_room"], "turn_off")], Answer::Click(true)).await;
    assert!(results.last().is_some_and(|r| r.contains("asked turn off")), "{results:?}");
    assert_eq!(w.posts(), [r#"light/turn_on {"entity_id":"light.kitchen"}"#, r#"light/turn_off {"entity_id":"light.living_room"}"#]);
}

#[test]
fn the_lists_hold_entity_ids_and_a_lock_is_never_unattended() {
    let ok = HomeSection { unattended: vec!["light.kitchen".into(), "cover.blind".into()], sensitive: vec!["switch.garage_relay".into()], ..Default::default() };
    assert!(ok.validate().is_ok());
    for bad in [
        HomeSection { sensitive: vec!["Light.Kitchen".into()], ..Default::default() },
        HomeSection { unattended: vec!["light kitchen".into()], ..Default::default() },
        HomeSection { unattended: vec!["lock.front_door".into()], ..Default::default() },
        HomeSection { unattended: vec!["switch.x".into()], sensitive: vec!["switch.x".into()], ..Default::default() },
        HomeSection { sensitive: (0..201).map(|i| format!("light.l{i}")).collect(), ..Default::default() },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
}
