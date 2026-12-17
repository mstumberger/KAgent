//! The tests of `settings.rs`.

use super::*;

#[test]
fn new_default_groups_are_enabled_once() {
    let mut s = Settings::defaults();
    s.tool_groups = vec!["system".into(), "desktop".into()];
    s.known_tool_groups = vec![];
    assert!(s.migrate_tool_groups());
    assert!(s.tool_groups.contains(&"security".to_string()) && s.tool_groups.contains(&"trace".to_string()));
    assert!(!s.tool_groups.contains(&"kernel".to_string()), "a group the user turned off stays off");
    // The user now turns security off again: it stays off.
    s.tool_groups.retain(|g| g != "security");
    assert!(!s.migrate_tool_groups());
    assert!(!s.tool_groups.contains(&"security".to_string()));
}

// `desktop_prefs`, `browser_config` and `voice_pauses_media` are tested in sections.rs.

#[test]
fn nested_patch_keeps_its_siblings() {
    let mut s = Settings::defaults();
    s.startup.greeting.text = "Pozdravljen!".into();
    // Scenario S17 item 4.
    s.patch(serde_json::json!({"startup": {"greeting": {"enabled": false}}})).unwrap();
    assert!(s.startup.autostart, "autostart is not named by the patch");
    assert!(!s.startup.greeting.enabled);
    assert_eq!(s.startup.greeting.text, "Pozdravljen!", "the greeting text is not named by the patch");
    // Arrays and scalars are replaced, deeper objects merged.
    s.patch(serde_json::json!({"toolGroups": ["system"], "persona": {"language": "sl"}})).unwrap();
    assert_eq!(s.tool_groups, vec!["system"]);
    assert_eq!((s.persona.language.as_str(), s.persona.name.as_str()), ("sl", "KAgent"));
    assert!(s.patch(serde_json::json!(["not", "an", "object"])).is_err());
}

#[test]
fn merge_patch_merges_objects_and_replaces_the_rest() {
    let mut base = serde_json::json!({"a": {"x": 1, "y": {"deep": 1}}, "list": [1, 2], "n": 1});
    merge_patch(&mut base, &serde_json::json!({"a": {"y": {"deeper": 2}}, "list": [], "n": null, "new": {"b": 1}}));
    assert_eq!(
        base,
        serde_json::json!({"a": {"x": 1, "y": {"deep": 1, "deeper": 2}}, "list": [], "n": null, "new": {"b": 1}})
    );
}

#[test]
fn invalid_tool_groups_and_overrides_are_rejected() {
    let mut s = Settings::defaults();
    let before = s.clone();
    assert!(s.patch(serde_json::json!({"toolGroups": ["system", "bogus"]})).is_err());
    assert!(s.patch(serde_json::json!({"toolGroups": ["shell"], "toolOverrides": {"shell": "maybe"}})).is_err());
    assert_eq!(s, before, "a rejected patch changes nothing, not even its valid part");
    s.patch(serde_json::json!({"toolGroups": ["shell", "router"], "toolOverrides": {"shell": "ask", "journal": "allow"}})).unwrap();
    assert_eq!(s.tool_groups, vec!["shell", "router"]);
    assert_eq!(s.tool_overrides["shell"], "ask");
    // `null` removes one override (the Tools section's "follows the mode"); the rest stays.
    s.patch(serde_json::json!({"toolOverrides": {"shell": null, "systemd": null}})).unwrap();
    assert_eq!(s.tool_overrides.len(), 1);
    assert_eq!(s.tool_overrides["journal"], "allow");
    // The whole object is still a map: `null` there would wipe every override.
    assert!(s.patch(serde_json::json!({"toolOverrides": null})).is_err());

    // An entry already in the file (hand-edited) is tolerated at load and does not
    // block a patch that does not name it.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, serde_json::json!({"toolGroups": ["system", "bogus"], "toolOverrides": {"shell": "maybe"}}).to_string()).unwrap();
    let mut s = Settings::load(&path).unwrap();
    assert!(s.tool_groups.contains(&"bogus".to_string()));
    s.patch(serde_json::json!({"maxIterations": 12})).unwrap();
    assert_eq!(s.max_iterations, 12);
}

#[test]
fn defaults_roundtrip_and_patch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let s = Settings::load(&path).unwrap();
    assert_eq!(s.permission_mode, PermissionMode::Ask);
    assert_eq!(s.tool_groups, DEFAULT_TOOL_GROUPS.iter().map(|g| g.to_string()).collect::<Vec<_>>());
    assert!(s.tool_groups.iter().any(|g| g == "security"));
    assert!(s.startup.autostart && s.startup.greeting.enabled, "startup defaults on");
    assert!(path.exists());

    let mut s2 = Settings::load(&path).unwrap();
    s2.patch(serde_json::json!({"permissionMode": "trusted", "futureKey": {"a": 1}})).unwrap();
    // Invalid values are rejected as a whole and leave settings untouched.
    assert!(s2.patch(serde_json::json!({"permissionMode": "yolo", "maxIterations": 1})).is_err());
    assert_eq!(s2.permission_mode, PermissionMode::Trusted);
    assert_ne!(s2.max_iterations, 1);
    assert_eq!(s2.permission_mode, PermissionMode::Trusted);
    assert_eq!(s2.extra.get("futureKey").and_then(|v| v.get("a")), Some(&serde_json::json!(1)));
    s2.save(&path).unwrap();
    let s3 = Settings::load(&path).unwrap();
    assert_eq!(s3.permission_mode, PermissionMode::Trusted);
    assert!(s3.extra.contains_key("futureKey"));

    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn an_old_max_output_tokens_stays_in_the_file_and_is_read_by_nothing() {
    // models.md section 6: the model's own output limit is the only source from S40 on.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"chatModel": "a::x", "options": {"maxOutputTokens": 4321, "temperature": 0.5}}"#).unwrap();
    let mut s = Settings::load(&path).unwrap();
    assert_eq!(s.options.max_output_tokens, Some(4321));
    s.patch(serde_json::json!({"maxIterations": 12})).unwrap();
    s.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap().options, ModelOptionsSerde { reasoning_level: None, max_output_tokens: Some(4321), temperature: Some(0.5) }, "kept through a patch and a save");
}

#[test]
fn an_old_reasoning_level_stays_in_the_file_and_is_read_by_nothing() {
    // picker.md section 2: a conversation chooses its effort from S41 on.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"chatModel": "a::x", "options": {"reasoningLevel": "high"}}"#).unwrap();
    let mut s = Settings::load(&path).unwrap();
    assert_eq!(s.options.reasoning_level.as_deref(), Some("high"));
    s.patch(serde_json::json!({"maxIterations": 12})).unwrap();
    s.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap().options, ModelOptionsSerde { reasoning_level: Some("high".into()), max_output_tokens: None, temperature: None }, "kept through a patch and a save");
}

/// A settings file as the daemon wrote it: `groups` switched on, `known` seen.
fn file_with(dir: &std::path::Path, groups: &[&str], known: Option<&[&str]>) -> std::path::PathBuf {
    let path = dir.join("settings.json");
    let mut v = serde_json::json!({"toolGroups": groups});
    if let Some(known) = known {
        v["knownToolGroups"] = serde_json::json!(known);
    }
    std::fs::write(&path, v.to_string()).unwrap();
    path
}

fn without<'a>(groups: &[&'a str], g: &str) -> Vec<&'a str> {
    groups.iter().copied().filter(|x| *x != g).collect()
}

#[test]
fn a_file_from_before_coders_gets_the_group_once_and_keeps_what_the_owner_switched_off() {
    let dir = tempfile::tempdir().unwrap();
    // The defaults as they were before `coders`; the owner had switched `web` off.
    let before = without(DEFAULT_TOOL_GROUPS, "coders");
    let path = file_with(dir.path(), &without(&before, "web"), Some(&before));
    let s = Settings::load(&path).unwrap();
    assert!(s.tool_groups.iter().any(|g| g == "coders"), "the new group is on: {:?}", s.tool_groups);
    assert!(!s.tool_groups.iter().any(|g| g == "web"), "the owner's choice stays");
    assert!(DEFAULT_TOOL_GROUPS.iter().all(|g| s.known_tool_groups.iter().any(|k| k == g)));
    // It was written: the next load changes nothing, and the owner can switch it off for good.
    let mut again = Settings::load(&path).unwrap();
    assert_eq!(again.tool_groups, s.tool_groups);
    again.tool_groups.retain(|g| g != "coders");
    again.save(&path).unwrap();
    assert!(!Settings::load(&path).unwrap().tool_groups.iter().any(|g| g == "coders"), "seen and switched off: stays off");
    // The tool is advertised to the model when its group is on (the registry's own mapping).
    assert_eq!(kagent_core::tools::group_of("coder_run"), "coders");
}

#[test]
fn a_group_the_owner_had_seen_and_removed_stays_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), &without(DEFAULT_TOOL_GROUPS, "coders"), Some(DEFAULT_TOOL_GROUPS));
    let s = Settings::load(&path).unwrap();
    assert!(!s.tool_groups.iter().any(|g| g == "coders"));
}

#[test]
fn every_default_group_arrives_in_a_file_that_never_saw_it() {
    for added in DEFAULT_TOOL_GROUPS {
        let dir = tempfile::tempdir().unwrap();
        let old = without(DEFAULT_TOOL_GROUPS, added);
        let s = Settings::load(&file_with(dir.path(), &old, Some(&old))).unwrap();
        assert!(s.tool_groups.iter().any(|g| g == added), "{added} arrives");
        assert_eq!(s.tool_groups.len(), DEFAULT_TOOL_GROUPS.len(), "and nothing else with it");
    }
}

#[test]
fn a_file_with_no_list_of_seen_groups_has_seen_the_original_nine() {
    let dir = tempfile::tempdir().unwrap();
    let nine = ["system", "kernel", "services", "files", "shell", "hardware", "skills", "change", "desktop"];
    // `shell` was switched off in a file from before the field existed: it stays off, the later groups arrive.
    let path = file_with(dir.path(), &without(&nine, "shell"), None);
    let s = Settings::load(&path).unwrap();
    assert!(!s.tool_groups.iter().any(|g| g == "shell"));
    for g in ["security", "trace", "tasks", "agent", "coders", "memory", "web"] {
        assert!(s.tool_groups.iter().any(|x| x == g), "{g}");
    }
}

#[test]
fn a_new_file_has_seen_every_group_so_a_choice_before_the_first_migration_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut s = Settings::load(&path).unwrap();
    assert!(DEFAULT_TOOL_GROUPS.iter().all(|g| s.known_tool_groups.iter().any(|k| k == g)));
    s.tool_groups.retain(|g| g != "web");
    s.save(&path).unwrap();
    assert!(!Settings::load(&path).unwrap().tool_groups.iter().any(|g| g == "web"), "switched off by the owner, not switched on again by the first load");
}
