//! tickets.md section 16.1: the Jira mirror writes to the owner's Jira; its switch and its project are his, on the screen only.

use super::*;

#[tokio::test]
async fn the_agent_cannot_switch_the_jira_mirror_on_or_move_it() {
    let h = host();
    let t = tool(&h);
    for change in [
        json!({"tickets.jiraMirror.enabled": true}),
        json!({"tickets.jiraMirror.project": "EVIL"}),
        json!({"tickets.jiraMirror": {"enabled": true, "project": "KA"}}),
    ] {
        let out = run(&t, json!({"action": "set", "changes": change})).await;
        assert!(out.is_error && out.content.contains("screen only"), "{change}: {}", out.content);
    }
    // The whole group is not a setting the tool takes (it names the keys, which are protected above).
    let out = run(&t, json!({"action": "set", "changes": {"tickets": {"jiraMirror": {"enabled": true, "project": "KA"}}}})).await;
    assert!(out.is_error, "{}", out.content);
    for key in ["tickets.jiraMirror", "tickets.jiraMirror.enabled", "tickets.jiraMirror.project", "tickets.jiraMirror.issueType"] {
        assert!(keys::is_protected(key), "{key}");
    }
    assert!(!h.settings().jira_mirror().enabled, "it stayed off");
}
