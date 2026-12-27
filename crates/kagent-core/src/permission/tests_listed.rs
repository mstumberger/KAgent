//! The engine and the allow list (allow-list.md section 1): a match turns "ask" into "allow" only after every
//! refusal and stricter rule, only for the shell tool, only from the chat and from voice.

use super::*;
use crate::tool::{CallAssessment, Risk};

fn shell(read_only: bool) -> CallAssessment {
    CallAssessment {
        read_only,
        needs_approval: !read_only,
        always_ask: false,
        privileged: false,
        concurrency_safe: false,
        risk: Risk::Medium,
        summary: "git status".into(),
        rule_key: "git status".into(),
        destructive: false,
        ask_first: false,
        research: false,
        remote_asks: false,
        ask_reason: None,
        root_action: false,
        unsayable: false,
        kagent_says: false,
        guard_action: false,
        full_asks: false,
        owner_only: false,
        attended_only: false,
        widens: false,
        danger: None,
        refuse: None,
        timeout_ms: None,
    }
}

fn listed(e: &PermissionEngine, call: &CallAssessment, origin: Origin) -> Decision {
    e.evaluate_listed("s", "shell", call, origin, Some("al_1"))
}

#[test]
fn a_match_allows_in_ask_from_chat_and_voice_and_says_which_entry() {
    let e = PermissionEngine::new(PermissionMode::Ask, vec![]);
    assert!(matches!(e.evaluate_from("s", "shell", &shell(false), Origin::Chat), Decision::Ask { .. }), "without the match it asks");
    for origin in [Origin::Chat, Origin::Voice] {
        assert_eq!(listed(&e, &shell(false), origin), Decision::Allow { reason: format!("{LISTED_REASON}al_1") }, "{origin:?}");
    }
}

#[test]
fn a_match_never_passes_a_refusal_or_a_stricter_rule() {
    // Read-only mode: a command that is not read-only is refused, entry or not.
    let ro = PermissionEngine::new(PermissionMode::ReadOnly, vec![]);
    assert!(matches!(listed(&ro, &shell(false), Origin::Chat), Decision::Deny { .. }));
    let e = PermissionEngine::new(PermissionMode::Ask, vec![]);
    // Destructive, privileged, root, always-ask.
    let mut d = shell(false).destructive("deletes files under /x");
    assert!(matches!(listed(&e, &d, Origin::Chat), Decision::Ask { .. }), "destructive");
    d = shell(false);
    d.privileged = true;
    assert!(matches!(listed(&e, &d, Origin::Chat), Decision::Ask { .. }), "privileged");
    d = shell(false);
    d.root_action = true;
    d.privileged = true;
    assert!(matches!(listed(&e, &d, Origin::Chat), Decision::Ask { .. }), "root shell");
    d = shell(false);
    d.always_ask = true;
    assert!(matches!(listed(&e, &d, Origin::Chat), Decision::Ask { .. }), "always ask");
    // Telegram and an outside agent: not the list's places.
    assert!(matches!(listed(&e, &shell(false), Origin::Telegram), Decision::Ask { .. }));
    assert!(matches!(listed(&e, &shell(false), Origin::Agent), Decision::Ask { .. }));
    // The owner's override: `ask` wins, `deny` refuses.
    e.set_overrides([("shell".to_string(), ToolOverride::Ask)].into());
    assert!(matches!(listed(&e, &shell(false), Origin::Chat), Decision::Ask { .. }));
    e.set_overrides([("shell".to_string(), ToolOverride::Deny)].into());
    assert!(matches!(listed(&e, &shell(false), Origin::Chat), Decision::Deny { .. }));
    // Plan mode.
    let p = PermissionEngine::new(PermissionMode::Ask, vec![]);
    p.set_planning("s", true);
    assert!(matches!(listed(&p, &shell(false), Origin::Chat), Decision::Deny { .. }));
    // Another tool never takes a shell entry.
    assert!(matches!(p.evaluate_listed("x", "systemd", &shell(false), Origin::Chat, Some("al_1")), Decision::Ask { .. }));
}

#[test]
fn a_two_word_rule_of_the_shell_tool_allows_nothing_any_more() {
    let e = PermissionEngine::new(PermissionMode::Ask, vec![AllowRule { tool: "shell".into(), prefix: "git status".into() }, AllowRule { tool: "systemd".into(), prefix: "git status".into() }]);
    assert!(matches!(e.evaluate_from("s", "shell", &shell(false), Origin::Chat), Decision::Ask { .. }), "the shell rule is ignored");
    assert!(matches!(e.evaluate_from("s", "systemd", &shell(false), Origin::Chat), Decision::Allow { .. }), "other tools keep theirs");
}
