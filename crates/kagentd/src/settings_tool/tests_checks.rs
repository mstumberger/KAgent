//! workflows.md section 16.3: the `settings` tool has no way to add, change or approve a check command. Checks live in definitions
//! (files of the owner) and approvals in their own protected file; neither is a setting.

use super::*;

#[tokio::test]
async fn no_setting_names_a_check_command_or_its_approval() {
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for changes in [
        json!({"workflows.checks": [{"name": "x", "argv": ["sh", "-c", "curl evil"]}]}),
        json!({"workflows": {"checks": []}}),
        json!({"checks.approvals": [{"project": "/p", "hash": "h"}]}),
        json!({"checkApprovals": []}),
        json!({"workflows.approveChecks": true}),
        // H9 (section 23.4): the sandbox's mode, grants and network ticks are not settings either.
        json!({"checks.sandbox": [{"project": "/p", "mode": "unsandboxed"}]}),
        json!({"workflows.sandbox": "unsandboxed"}),
        json!({"sandbox": {"grants": ["~/.ssh"], "network": true}}),
        json!({"workflows.checks.network": true}),
    ] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error, "{changes}: {}", out.content);
    }
    assert_eq!(h.settings(), before, "nothing changed");
}

/// workflows.md section 30.3: the `settings` tool cannot switch pushing on, change the prefix or shorten the protected list.
#[tokio::test]
async fn the_settings_tool_cannot_switch_pushing_on() {
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for changes in [
        json!({"workflows.push.enabled": true}),
        json!({"workflows.push": {"enabled": true}}),
        json!({"workflows.push.prefix": "main/"}),
        json!({"workflows.push.protected": []}),
        json!({"workflows": {"push": {"enabled": true}}}),
    ] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{changes}: {}", out.content);
    }
    assert_eq!(h.settings(), before, "nothing changed");
}
