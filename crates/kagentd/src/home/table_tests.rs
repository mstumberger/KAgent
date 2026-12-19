//! The fixed table (home-assistant.md section 5.1): what is in it, and that nothing outside it passes `check`.

use serde_json::json;

use super::table::{check, find, sensitive, TABLE};

#[test]
fn the_table_is_the_spec_and_nothing_else() {
    let rows: Vec<String> = TABLE.iter().map(|a| format!("{}.{}", a.domain, a.service)).collect();
    assert_eq!(rows.len(), 43);
    assert!(rows.contains(&"media_player.volume_up".to_string()) && rows.contains(&"media_player.volume_down".to_string()));
    for never in ["homeassistant.restart", "lock.open", "alarm_control_panel.alarm_trigger", "camera.turn_on", "script.reload", "conversation.process", "media_player.play_media", "light.turn_on_x"] {
        assert!(!rows.contains(&never.to_string()), "{never} is not in the table");
    }
    assert!(TABLE.iter().all(|a| a.service.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')), "a service is a fixed word");
}

#[test]
fn a_good_input_becomes_one_plan() {
    let p = check(&json!({"action": "act", "entity_ids": ["light.kitchen", "light.hall"], "command": "turn_on", "brightness_pct": 40, "rgb_color": [255, 120, 0]}), 20).unwrap();
    assert_eq!(p.targets.len(), 2);
    assert_eq!(p.data, serde_json::from_value::<serde_json::Map<String, serde_json::Value>>(json!({"brightness_pct": 40, "rgb_color": [255, 120, 0]})).unwrap());
    let mixed = check(&json!({"entity_ids": ["light.a", "switch.b", "fan.c"], "command": "turn_off"}), 20).unwrap();
    assert_eq!(mixed.targets.iter().map(|(_, a)| a.domain).collect::<Vec<_>>(), ["light", "switch", "fan"]);
    let pos = check(&json!({"entity_ids": ["cover.blind"], "command": "set_position", "position": 30.0}), 20).unwrap();
    assert_eq!(pos.data["position"], json!(30), "a whole number written as 30.0 is taken");
    assert!(check(&json!({"entity_ids": ["light.a"], "command": "turn_on", "brightness_pct": null}), 20).unwrap().data.is_empty(), "a null is no parameter");
}

#[test]
fn everything_outside_the_table_is_refused_with_a_reason() {
    let ids = |n: usize| (0..n).map(|i| format!("light.l{i}")).collect::<Vec<_>>();
    for (input, why) in [
        (json!({"entity_ids": ["lock.front"], "command": "open"}), "open is not an action of lock"),
        (json!({"entity_ids": ["camera.door"], "command": "turn_on"}), "camera is not a domain KAgent controls"),
        (json!({"entity_ids": ["homeassistant.x"], "command": "restart"}), "not a domain KAgent controls"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "brightness_pct": 150}), "brightness_pct is a number from 0 to 100"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "brightness_pct": "max"}), "brightness_pct"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "rgb_color": [300, 0, 0]}), "rgb_color is three whole numbers"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "rgb_color": [1, 2]}), "rgb_color"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "color_temp_kelvin": 50}), "color_temp_kelvin"),
        (json!({"entity_ids": ["switch.a"], "command": "turn_on", "brightness_pct": 10}), "does not take brightness_pct"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "code": "1234"}), "code is not a parameter of any action"),
        (json!({"entity_ids": ["light.a"], "command": "turn_on", "service": "lock.unlock"}), "service is not a parameter"),
        (json!({"entity_ids": ["cover.a"], "command": "set_position"}), "needs position"),
        (json!({"entity_ids": ["climate.a"], "command": "set_temperature", "temperature": 500}), "temperature is a number from 5 to 95"),
        (json!({"entity_ids": ["climate.a"], "command": "set_hvac_mode", "hvac_mode": "turbo"}), "hvac_mode is one of"),
        (json!({"entity_ids": ["media_player.a"], "command": "volume_set", "volume_level": 2}), "volume_level is a number from 0 to 1"),
        (json!({"entity_ids": ["media_player.a"], "command": "volume_mute", "is_volume_muted": "yes"}), "true or false"),
        (json!({"entity_ids": ids(21), "command": "turn_off"}), "at most 20 entities"),
        (json!({"entity_ids": ["light.a", "light.a"], "command": "turn_off"}), "named twice"),
        (json!({"entity_ids": ["Light.A"], "command": "turn_off"}), "is not an entity id"),
        (json!({"entity_ids": ["light.a/../../config"], "command": "turn_off"}), "is not an entity id"),
        (json!({"entity_ids": [], "command": "turn_off"}), "at least one"),
        (json!({"entity_ids": ["light.a"]}), "give command"),
        (json!({"command": "turn_off"}), "give entity_ids"),
    ] {
        let e = check(&input, 20).unwrap_err();
        assert!(e.contains(why), "{input}: {e}");
    }
    assert!(check(&json!({"entity_ids": ids(21), "command": "turn_off"}), 25).is_ok(), "the cap is the setting");
    assert!(find("lock", "unlock").is_some() && find("lock", "open").is_none());
}

#[test]
fn sensitive_is_by_domain_and_by_the_class_of_a_cover() {
    for id in ["lock.front", "alarm_control_panel.home", "valve.water", "siren.hall", "scene.night", "script.anything"] {
        assert!(sensitive(id, Some("")), "{id}");
    }
    for class in ["garage", "door", "gate"] {
        assert!(sensitive("cover.x", Some(class)), "{class}");
    }
    assert!(sensitive("cover.x", None), "a cover whose class was not read counts as sensitive");
    // A cover with no class is sensitive since the security review (finding 2): relay and template garage doors often have none.
    assert!(sensitive("cover.x", Some("")));
    for (id, class) in [("cover.blind", Some("blind")), ("light.a", None), ("switch.a", None), ("button.a", None), ("media_player.a", None)] {
        assert!(!sensitive(id, class), "{id} {class:?}");
    }
}
