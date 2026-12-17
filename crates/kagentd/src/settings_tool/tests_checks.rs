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
    ] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error, "{changes}: {}", out.content);
    }
    assert_eq!(h.settings(), before, "nothing changed");
}
