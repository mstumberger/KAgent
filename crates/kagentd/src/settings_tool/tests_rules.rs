//! routes.md section 12.2: the provider rule of a project through the `settings` tool.

use super::*;

/// Security (routes.md section 12.2): the agent can never set, widen or remove a project's provider rule.
#[tokio::test]
async fn a_projects_provider_rule_is_the_owners_and_the_tool_cannot_set_widen_or_remove_it() {
    let h = host();
    let t = tool(&h);
    let folder = std::fs::canonicalize(h.dir.path()).unwrap().display().to_string();
    h.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&folder: {"mode": "localOnly"}}}})).unwrap();
    let before = h.settings();
    for changes in [
        json!({"projectRules": {"rules": {}}}),
        json!({format!("projectRules.rules.{folder}.mode"): "any"}),
        json!({"projectRules.rules": {}}),
        json!({"projectRules": {"rules": {&folder: null}}}),
        json!({"projectRules": {"rules": {&folder: {"mode": "allow", "providers": ["gemini"]}}}}),
        json!({"projectRules": null}),
    ] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{changes}: {}", out.content);
    }
    assert!(keys::is_protected("projectRules") && keys::is_protected("projectRules.rules"));
    assert_eq!(h.settings(), before, "the rule is as the owner set it");
}

/// Security (allow-list.md section 5): the list of allowed commands is no setting, and the old rules are the owner's.
#[tokio::test]
async fn the_tool_cannot_reach_the_allow_list_nor_the_rules() {
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for changes in [
        json!({"allowList": [{"program": "/usr/bin/bash", "args": []}]}),
        json!({"allowList.entries": []}),
        json!({"rules": [{"tool": "shell", "prefix": "bash -c"}]}),
        json!({"rules": []}),
    ] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error, "{changes}: {}", out.content);
    }
    assert_eq!(h.settings(), before);
}
