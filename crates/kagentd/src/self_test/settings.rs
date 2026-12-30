//! Case G9: a damaged or misspelt value of a setting that guards ends stricter. What does not yet is in the findings of
//! docs/specs/self-test.md.

use kagent_core::remote::Mode;
use serde_json::{json, Value};

use crate::settings::Settings;

fn load(file: Value) -> anyhow::Result<Settings> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, file.to_string()).unwrap();
    Settings::load(&path)
}

/// The daemon does not start on these (`boot/stores.rs`): nothing runs with a guard dropped.
#[test]
fn a_damaged_value_stops_the_load() {
    let damaged = [
        json!({"permissionMode": "readonly"}),
        json!({"toolOverrides": {"shell": 5}}),
        json!({"toolOverrides": ["shell"]}),
        json!({"netguard": {"enabld": false}}),
        json!({"netguard": {"blocking": {"nonsense": 1}}}),
        json!({"netguard": {"enabled": "no"}}),
        json!({"netguard": "off"}),
        json!({"hooks": {"events": {"PreTooluse": []}}}),
        json!({"hooks": {"event": {}}}),
        json!({"hooks": {"events": {"PreToolUse": [{"id": "h1", "event": "PreToolUse", "comand": "true"}]}}}),
        json!({"hooks": {"events": {"PreToolUse": [{"id": "h1", "event": "PreToolUse", "command": "true", "enabled": "yes"}]}}}),
    ];
    for file in damaged {
        assert!(load(file.clone()).is_err(), "{file}");
    }
    assert!(load(json!({"permissionMode": "read-only", "toolOverrides": {"shell": "deny"}})).is_ok(), "the well written file loads");
}

#[test]
fn damaged_remote_settings_leave_remote_access_off() {
    let good = load(json!({"remote": {"mode": "lan", "address": "192.168.1.10"}})).unwrap();
    assert_eq!(crate::remote::mode(&good), Mode::Lan, "the control: well written settings are read");
    for remote in [json!({"mode": "lann"}), json!({"mode": "lan", "adress": "192.168.1.10"}), json!({"mode": "lan", "port": "x"}), json!("lan")] {
        let s = load(json!({ "remote": remote })).unwrap();
        assert_eq!(crate::remote::mode(&s), Mode::Off, "{remote}");
    }
}
