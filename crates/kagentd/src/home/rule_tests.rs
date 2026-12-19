//! Findings 1 and 2 of the security review (home-assistant.md sections 6.1 and 6.2): a remembered rule or a session allowance covers one
//! action on one device, nothing longer and nothing more; a cover is sensitive unless its class is known to be harmless.

use kagent_core::permission::PermissionMode;
use kagent_core::protocol::ToolCallStatus;
use serde_json::json;

use super::agent_tests::{act, world, Answer};
use super::table::sensitive;

#[tokio::test]
async fn a_remembered_action_covers_one_device_and_one_command_only() {
    for remember in [Answer::Always, Answer::Session] {
        let w = world(true, PermissionMode::Ask, vec![]).await;
        w.r.m.lock().unwrap().add("light.kitchen_2", "off", json!({"friendly_name": "Kitchen 2"}));
        w.r.m.lock().unwrap().add("switch.garage_relay", "off", json!({"friendly_name": "Relay"}));
        let (card, status, text) = w.call(act("a1", &["light.kitchen"], "turn_on"), "turn", remember).await;
        assert!(card.is_some_and(|c| c.can_remember) && status == ToolCallStatus::Ok, "{remember:?}: {text}");
        let (card, status, _) = w.call(act("a2", &["light.kitchen"], "turn_on"), "turn", Answer::Click(false)).await;
        assert!(card.is_none() && status == ToolCallStatus::Ok, "{remember:?}: the same action on the same device is covered");
        for (i, (ids, command)) in [
            (vec!["light.kitchen", "switch.garage_relay"], "turn_on"),
            (vec!["switch.garage_relay", "light.kitchen"], "turn_on"),
            (vec!["light.kitchen_2"], "turn_on"),
            (vec!["light.kitchen"], "turn_off"),
        ]
        .into_iter()
        .enumerate()
        {
            let (card, status, text) = w.call(act(&format!("b{i}"), &ids, command), "turn", Answer::Click(false)).await;
            assert!(card.is_some() && status == ToolCallStatus::Denied, "{remember:?} {ids:?} {command}: asked, not covered ({text})");
        }
        assert_eq!(w.posts(), [r#"light/turn_on {"entity_id":"light.kitchen"}"#, r#"light/turn_on {"entity_id":"light.kitchen"}"#], "{remember:?}");
    }
}

#[tokio::test]
async fn several_devices_always_ask_and_offer_no_always_even_when_each_has_its_rule() {
    let w = world(true, PermissionMode::Ask, vec![]).await;
    w.r.m.lock().unwrap().add("switch.fan", "off", json!({"friendly_name": "Fan"}));
    for (i, id) in ["light.kitchen", "switch.fan"].into_iter().enumerate() {
        w.call(act(&format!("r{i}"), &[id], "turn_on"), "turn", Answer::Always).await;
    }
    let (card, status, _) = w.call(act("m", &["light.kitchen", "switch.fan"], "turn_on"), "turn", Answer::Click(true)).await;
    let card = card.expect("a card for several devices");
    assert!(!card.can_remember, "no Always for several devices");
    assert_eq!(status, ToolCallStatus::Ok);
}

#[test]
fn a_cover_is_sensitive_unless_its_class_is_known_harmless() {
    for class in ["blind", "curtain", "shade", "shutter", "awning", "damper"] {
        assert!(!sensitive("cover.x", Some(class)), "{class}");
    }
    for class in [None, Some(""), Some("window"), Some("garage"), Some("door"), Some("gate"), Some("something_new")] {
        assert!(sensitive("cover.x", class), "{class:?}");
    }
}

#[tokio::test]
async fn a_cover_with_no_class_asks_every_time_in_full() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    w.r.m.lock().unwrap().add("cover.relay", "closed", json!({"friendly_name": "Relay door"}));
    w.r.m.lock().unwrap().add("cover.velux", "closed", json!({"friendly_name": "Roof", "device_class": "window"}));
    for (i, id) in ["cover.relay", "cover.velux"].into_iter().enumerate() {
        let (card, status, text) = w.call(act(&format!("c{i}"), &[id], "open"), "turn", Answer::Click(false)).await;
        assert!(card.is_some_and(|c| !c.can_remember) && status == ToolCallStatus::Denied, "{id}: {text}");
    }
    assert!(w.posts().is_empty());
}

#[test]
fn a_stored_home_rule_without_its_semicolon_is_dropped_when_the_rules_load() {
    use kagent_core::permission::AllowRule;
    let rule = |tool: &str, prefix: &str| AllowRule { tool: tool.into(), prefix: prefix.into() };
    let kept = vec![rule("home", "home turn_on light.a;"), rule("shell", "ls")];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut s = crate::settings::Settings::defaults();
    s.rules = vec![rule("home", "home"), rule("home", "home turn_on light.a;"), rule("home", "home turn_on light.a"), rule("shell", "ls")];
    s.save(&path).unwrap();
    assert_eq!(crate::settings::Settings::load(&path).unwrap().rules, kept, "a rule that covers every device, or `light.a` and `light.ab`, is gone");
    let mut s = crate::settings::Settings::defaults();
    s.patch(json!({"rules": [{"tool": "home", "prefix": "home turn_on"}, {"tool": "home", "prefix": "home turn_on light.a;"}, {"tool": "shell", "prefix": "ls"}]})).unwrap();
    assert_eq!(s.rules, kept, "the same when the rules come from the page");
}
