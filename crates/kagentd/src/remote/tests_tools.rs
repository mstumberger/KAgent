//! What needs a Step-up on a route needs it also when a tool call does the same thing (remote.md section 9.2): the tools' own `assess`, and
//! what the engine and the broker make of it in every permission mode, with a phone behind the call and without one.

use kagent_core::audit::remote::{scope, RemoteOrigin};
use kagent_core::permission::{needs_step_up, AllowRule, ApprovalDecision, ApprovalRequest, Decision, Origin, PermissionEngine, PermissionMode, ToolOverride};
use kagent_core::tool::CallAssessment;
use serde_json::{json, Value};

use super::tests_step_up::card;

pub const MODES: [PermissionMode; 3] = [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full];

pub fn phone() -> Option<RemoteOrigin> {
    Some(RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), ..Default::default() })
}

/// An engine that would allow the call if anything could: an override, a remembered rule and one of the conversation.
fn willing(mode: PermissionMode, tool: &str) -> PermissionEngine {
    let all = || AllowRule { tool: tool.into(), prefix: String::new() };
    let e = PermissionEngine::new(mode, vec![all()]);
    e.set_overrides([(tool.to_string(), ToolOverride::Allow)].into());
    e.add_session_rule("s", all());
    e
}

/// The card `Agent::authorize` makes of an assessment, as far as a Step-up looks at it.
pub fn card_of(a: &CallAssessment) -> ApprovalRequest {
    ApprovalRequest { privileged: a.privileged, destructive: a.destructive, root_action: a.root_action, widens: a.signed_from_phone(), ..card() }
}

/// Whether a phone's yes to the call is signed, in every mode.
pub async fn is_signed(tool: &str, a: &CallAssessment) -> bool {
    if a.read_only || !needs_step_up(&card_of(a), &ApprovalDecision::AllowOnce) {
        return false;
    }
    let mut asks = true;
    for mode in MODES {
        for origin in [Origin::Chat, Origin::Voice] {
            let e = willing(mode, tool);
            let decision = scope(phone(), async { e.evaluate_listed("s", tool, a, origin, Some("al_1")) }).await;
            asks &= matches!(decision, Decision::Ask { .. });
        }
    }
    asks
}

/// Without a phone the flag decides nothing: the decision is the one of the same call without it.
pub fn the_window_is_as_before(tool: &str, a: &CallAssessment) {
    let without = CallAssessment { widens: false, ..a.clone() };
    for mode in MODES {
        for origin in [Origin::Chat, Origin::Voice, Origin::Telegram] {
            for e in [PermissionEngine::new(mode, vec![]), willing(mode, tool)] {
                assert_eq!(e.evaluate_from("s", tool, a, origin), e.evaluate_from("s", tool, &without, origin), "{tool} {mode:?} {origin:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_tool_that_does_what_a_signed_route_does_is_signed_in_every_mode() {
    let dir = tempfile::tempdir().unwrap();
    let tools = crate::tool_catalog::full_registry(dir.path());
    let assess = |tool: &str, input: Value| tools.get(tool).unwrap_or_else(|| panic!("no tool {tool}")).assess(&input);
    let skill = kagent_core::agent::hooks::protect::dirs().0.join("skills/x/SKILL.md").to_string_lossy().to_string();
    for (tool, input) in [
        ("skill_save", json!({"name": "x", "description": "d", "body": "b"})),
        ("tasks", json!({"action": "add", "title": "t"})),
        ("tasks", json!({"action": "update", "id": "t_1"})),
        ("tasks", json!({"action": "resume", "id": "t_1"})),
        ("tasks", json!({"action": "run", "id": "t_1"})),
        ("router_block_ip", json!({"address": "203.0.113.9", "minutes": 5})),
        ("router_unblock_ip", json!({"address": "203.0.113.9"})),
        ("network_quarantine", json!({"device": "aa:bb:cc:dd:ee:ff"})),
        ("network_release", json!({"device": "aa:bb:cc:dd:ee:ff"})),
        ("guard_pause", json!({"minutes": 5})),
        ("write_file", json!({"path": skill, "content": "x"})),
        ("edit_file", json!({"path": skill, "old": "x", "new": "y"})),
        ("shell", json!({"command": format!("echo x > {skill}")})),
        ("terminal", json!({"action": "send", "text": format!("cp a.md {skill}")})),
    ] {
        let a = assess(tool, input.clone());
        assert!(is_signed(tool, &a).await, "{tool} {input}: {a:?}");
        the_window_is_as_before(tool, &a);
    }
    for (tool, input) in [("tasks", json!({"action": "cancel", "id": "t_1"})), ("tasks", json!({"action": "list"})), ("skill_delete", json!({"name": "x"})), ("write_file", json!({"path": "~/notes.md", "content": "x"}))] {
        let a = assess(tool, input.clone());
        assert!(!is_signed(tool, &a).await && !a.widens, "{tool} {input}");
    }
}

/// A read-only mode and a tool that is switched off refuse from a phone too: the flag never turns a no into a question.
#[tokio::test]
async fn a_refusal_stays_a_refusal() {
    let mut a = CallAssessment { ..tasks_add() };
    a.widens = true;
    let e = PermissionEngine::new(PermissionMode::ReadOnly, vec![]);
    let denied = scope(phone(), async { e.evaluate("s", "tasks", &a) }).await;
    assert!(matches!(denied, Decision::Deny { .. }), "{denied:?}");
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    e.set_overrides([("tasks".to_string(), ToolOverride::Deny)].into());
    assert!(matches!(scope(phone(), async { e.evaluate("s", "tasks", &a) }).await, Decision::Deny { .. }));
}

fn tasks_add() -> CallAssessment {
    let dir = tempfile::tempdir().unwrap();
    crate::tool_catalog::full_registry(dir.path()).get("tasks").unwrap().assess(&json!({"action": "add"}))
}

/// Home Assistant's locks, alarms and doors (home-assistant.md section 7): "the owner's own click" is a signed one from a phone.
#[tokio::test]
async fn an_action_only_the_owner_allows_is_signed_from_a_phone() {
    use kagent_core::tool::Tool;
    let r = crate::home::tool_tests::rig(true).await;
    for (entity, command, signed) in [("lock.front_door", "unlock", true), ("cover.garage", "open", true), ("light.kitchen", "turn_on", false)] {
        let input = json!({"action": "act", "entity_ids": [entity], "command": command});
        r.tool.prime(&input).await;
        let a = r.tool.assess(&input);
        assert_eq!((a.owner_only, is_signed("home", &a).await), (signed, signed), "{entity} {command}: {a:?}");
        the_window_is_as_before("home", &a);
    }
}

/// The card of a project's rule (`click_only`) is the owner's click: not Telegram, not a stored rule, and from a phone a signed one.
#[test]
fn a_card_of_a_projects_rule_is_signed_from_a_phone() {
    let plain = ApprovalRequest { privileged: false, ..card() };
    let ruled = ApprovalRequest { click_only: true, ..plain.clone() };
    for yes in [ApprovalDecision::AllowOnce, ApprovalDecision::AllowSession] {
        assert!(needs_step_up(&ruled, &yes) && !needs_step_up(&plain, &yes));
    }
    assert!(!needs_step_up(&ruled, &ApprovalDecision::Deny { reason: None }), "a no is free");
}
