//! The `home` tool in voice (home-assistant.md section 10): declared to the live model whatever `voice.toolGroups` holds while the
//! integration is on, never while it is off; a live call runs the way `live/tool_call.rs` runs one; a pipeline turn (`Via::Voice`) of a
//! fake model reaches the fake Home Assistant.

use kagent_core::permission::{Origin, PermissionMode};
use kagent_core::protocol::{ToolCall, ToolCallStatus, Via};
use kagent_core::tool::PrivilegeMethod;
use serde_json::json;

use super::agent_tests::{act, world, Answer, World};
use crate::live::brain::select_tools;
use crate::sections::VoiceBrain;

fn declared(w: &World, mode: VoiceBrain) -> Vec<String> {
    select_tools(w.agent.advertised_specs(), mode, &[]).into_iter().map(|t| t.name).collect()
}

/// The steps of the live bridge for one call: refused first, looked up, asked out loud when the gate says so, then run as "live".
async fn live(w: &World, call: ToolCall) -> (bool, ToolCallStatus, String) {
    if let Some(why) = w.agent.refusal_before_asking(&w.session, &call, PrivilegeMethod::None, Origin::Voice).await {
        return (false, ToolCallStatus::Denied, why);
    }
    w.agent.prime_call_as(&w.session, &call, PrivilegeMethod::None).await;
    let (_, asked) = w.agent.voice_gate(&w.session, &call).expect("a known tool");
    let (_, status, text) = w.call(call, "live", Answer::Spoken).await;
    (asked, status, text)
}

#[tokio::test]
async fn the_live_model_is_declared_home_whatever_the_groups_and_only_while_it_is_on() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    for mode in [VoiceBrain::Live, VoiceBrain::Auto] {
        assert!(declared(&w, mode).contains(&"home".to_string()), "{mode:?}: on, declared with no group chosen");
    }
    assert!(!declared(&w, VoiceBrain::Routed).contains(&"home".to_string()), "routed: the Brain has it, the live model only talks");
    let off = world(false, PermissionMode::Full, vec![]).await;
    for mode in [VoiceBrain::Live, VoiceBrain::Auto] {
        assert!(!declared(&off, mode).contains(&"home".to_string()), "{mode:?}: off, never declared");
    }
}

#[tokio::test]
async fn a_live_call_reads_and_acts_and_a_lock_is_asked_out_loud() {
    let w = world(true, PermissionMode::Full, vec![]).await;
    let (asked, status, text) = live(&w, ToolCall { id: "l1".into(), name: "home".into(), input: json!({"action": "list", "name": "kitchen"}) }).await;
    assert!(!asked && status == ToolCallStatus::Ok && text.contains("light.kitchen | Kitchen lamp | off"), "{text}");
    let (asked, status, text) = live(&w, act("l2", &["light.kitchen"], "turn_on")).await;
    assert!(!asked && status == ToolCallStatus::Ok && text.contains("now on") && text.contains("done."), "full: an ordinary action is not asked: {text}");
    let (asked, status, text) = live(&w, act("l3", &["lock.front_door"], "unlock")).await;
    assert!(asked, "a lock is asked out loud in full");
    assert_eq!(status, ToolCallStatus::Ok, "the owner's spoken yes is enough: {text}");
    assert_eq!(w.posts(), [r#"light/turn_on {"entity_id":"light.kitchen"}"#, r#"lock/unlock {"entity_id":"lock.front_door"}"#]);
    // Off: refused before anything is asked, and nothing reaches Home Assistant.
    w.r.settings.write().unwrap().patch(json!({"home": {"enabled": false}})).unwrap();
    let before = w.requests();
    let (_, status, _) = live(&w, act("l4", &["light.kitchen"], "turn_off")).await;
    assert_eq!((status, w.requests()), (ToolCallStatus::Denied, before));
}

#[tokio::test]
async fn a_pipeline_voice_turn_of_the_brain_runs_the_tool() {
    let w = world(true, PermissionMode::Trusted, vec![]).await;
    let (cards, results) = w.turn(Via::Voice, vec![act("p1", &["light.living_room"], "turn_off")], Answer::Spoken).await;
    assert!(cards.is_empty(), "trusted: an ordinary action is allowed, as in chat");
    assert!(results.iter().any(|r| r.contains("- Living Room Lamp (light.living_room): asked turn off; now off: done.")), "{results:?}");
    assert!(w.model.declared.lock().unwrap()[0].contains(&"home".to_string()), "the turn's model was given the tool");
    assert_eq!(w.posts(), [r#"light/turn_off {"entity_id":"light.living_room"}"#]);
    let (cards, results) = w.turn(Via::Voice, vec![act("p2", &["lock.front_door"], "unlock")], Answer::Click(false)).await;
    assert!(cards.len() == 1 && !cards[0].can_remember, "a lock is asked in a voice turn too, with no Always");
    assert!(results.last().is_some_and(|r| !r.contains("asked unlock")), "{results:?}");
    assert_eq!(w.posts().len(), 1, "the owner said no: nothing was sent");
}
