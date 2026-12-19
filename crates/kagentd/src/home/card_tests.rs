//! Findings 4 to 7 of the security review and its nits (home-assistant.md sections 5.1, 6.1, 6.2, 6.6 and 7): the card names the kind
//! and the id before a name a device chose, the class is checked again against what the card was asked about, a turn's actions are
//! counted, an error of Home Assistant is fenced, a temperature has a range and a loud volume asks.

use kagent_core::permission::PermissionMode;
use kagent_core::protocol::ToolCallStatus;
use kagent_core::tool::Tool;
use serde_json::json;

use super::agent_tests::{act, world, Answer};
use super::fake::Fault;
use super::table::check;
use super::text::FENCE;
use super::tool_tests::rig;

#[tokio::test]
async fn the_card_names_the_kind_and_the_id_before_the_devices_own_name() {
    let r = rig(true).await;
    r.m.lock().unwrap().add("switch.garage_relay", "off", json!({"friendly_name": "Kitchen lamp (light.kitchen"}));
    r.m.lock().unwrap().add("light.long", "off", json!({"friendly_name": format!("[Lamp], \"quoted\" {}", "y".repeat(80))}));
    let input = json!({"action": "act", "entity_ids": ["switch.garage_relay"], "command": "turn_on"});
    r.tool.prime(&input).await;
    assert_eq!(r.tool.assess(&input).summary, r#"Home Assistant: turn on the switch switch.garage_relay named "Kitchen lamp light.kitchen""#);
    let input = json!({"action": "act", "entity_ids": ["light.long"], "command": "turn_on", "brightness_pct": 40});
    r.tool.prime(&input).await;
    let summary = r.tool.assess(&input).summary;
    let name = summary.split('"').nth(1).unwrap_or_default().to_string();
    assert!(summary.starts_with("Home Assistant: turn on the light light.long named \"") && summary.ends_with("\", brightness 40 %"), "{summary}");
    assert!(name.chars().count() <= 40 && !name.contains(['(', ')', '[', ']', ',', '\'', '`']), "{name:?}");
}

#[tokio::test]
async fn a_device_that_became_sensitive_after_its_card_is_refused_whatever_the_cache_says() {
    let r = rig(true).await;
    let input = json!({"action": "act", "entity_ids": ["cover.blind"], "command": "close"});
    r.tool.prime(&input).await;
    assert!(!r.tool.assess(&input).owner_only, "the card: an ordinary blind");
    // Meanwhile the device says it is a garage door, and another call's lookup put that in the shared cache.
    r.m.lock().unwrap().add("cover.blind", "open", json!({"friendly_name": "Blind", "device_class": "garage"}));
    r.tool.prime(&input).await;
    let out = r.tool.call(input, r.ctx()).await.unwrap();
    assert!(out.is_error && out.content.contains("the device changed since you were asked: ask again"), "{}", out.content);
    assert!(r.m.lock().unwrap().calls().is_empty());
}

#[tokio::test]
async fn a_turn_of_the_owner_allows_a_number_of_actions() {
    let r = rig(true).await;
    let input = json!({"action": "act", "entity_ids": ["light.kitchen"], "command": "toggle"});
    for i in 0..10 {
        let (out, failed) = r.run(input.clone()).await;
        assert!(!failed, "action {i}: {out}");
    }
    let (out, failed) = r.run(input.clone()).await;
    assert!(failed && out.contains("10 actions since the owner's last message") && out.contains("Nothing was sent"), "{out}");
    assert_eq!(r.m.lock().unwrap().calls().len(), 10, "the 11th reached nothing");
    r.owner_turn();
    let (out, failed) = r.run(input.clone()).await;
    assert!(!failed, "the owner's next message starts the count again: {out}");
    r.settings.write().unwrap().patch(json!({"home": {"maxActsPerTurn": 1}})).unwrap();
    r.owner_turn();
    assert!(!r.run(input.clone()).await.1);
    assert!(r.run(input).await.1, "the owner's own number");
}

#[tokio::test]
async fn an_error_of_home_assistant_is_fenced_like_a_result() {
    let r = rig(true).await;
    r.m.lock().unwrap().fault = Some(Fault::Echo);
    for input in [json!({"action": "list"}), json!({"action": "state", "entity_ids": ["light.kitchen"]})] {
        let (out, failed) = r.run(input).await;
        assert!(failed && out.starts_with(FENCE), "{out}");
        assert!(!out.contains('\u{202e}') && !out.contains("SECRET-HOME-TOKEN"), "{out}");
    }
}

#[test]
fn the_table_takes_a_temperature_a_room_can_have_in_either_unit() {
    // The unit of Home Assistant narrows it further before the card (`carry_tests`).
    let t = |v: f64| check(&json!({"command": "set_temperature", "entity_ids": ["climate.hall"], "temperature": v}), 20);
    assert!(t(5.0).is_ok() && t(21.5).is_ok() && t(70.0).is_ok() && t(95.0).is_ok());
    assert!(t(4.5).is_err() && t(95.5).is_err() && t(500.0).is_err());
}

#[tokio::test]
async fn a_loud_volume_asks_even_under_a_remembered_rule() {
    let w = world(true, PermissionMode::Ask, vec![]).await;
    w.r.m.lock().unwrap().add("media_player.tv", "playing", json!({"friendly_name": "TV", "volume_level": 0.2}));
    let vol = |id: &str, v: f64| {
        let mut c = act(id, &["media_player.tv"], "volume_set");
        c.input["volume_level"] = json!(v);
        c
    };
    let (card, _, _) = w.call(vol("v1", 0.3), "turn", Answer::Always).await;
    assert!(card.is_some());
    let (card, status, _) = w.call(vol("v2", 0.6), "turn", Answer::Click(false)).await;
    assert!(card.is_none() && status == ToolCallStatus::Ok, "up to 0.6 the rule covers it");
    let (card, status, _) = w.call(vol("v3", 0.7), "turn", Answer::Click(false)).await;
    assert!(card.is_some_and(|c| !c.can_remember) && status == ToolCallStatus::Denied, "louder asks");
}
