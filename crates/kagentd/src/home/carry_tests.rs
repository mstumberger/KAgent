//! Second security review (home-assistant.md sections 5.1 and 6.2): the decision of a card travels with its own call, so two identical
//! calls never swap it; a temperature is checked in the unit of the owner's Home Assistant; `volume_up` on a loud player asks.

use kagent_core::permission::PermissionMode;
use kagent_core::tool::{Tool, ToolContext};
use serde_json::{json, Value};

use super::agent_tests::{act, world, Answer};
use super::tool_tests::{ctx, rig, Rig};

fn call_ctx(session: &str, call: &str) -> ToolContext {
    ToolContext { session_id: session.into(), call_id: call.into(), ..ctx() }
}

fn garage(r: &Rig, class: &str) {
    r.m.lock().unwrap().add("cover.door", "open", json!({"friendly_name": "Door", "device_class": class}));
}

/// `prime`, the assessment of the card and `precheck` of one call: what the agent does before the card.
async fn ask(r: &Rig, input: &Value, c: &ToolContext) -> bool {
    r.tool.prime(input).await;
    let card = r.tool.assess(input);
    assert!(r.tool.precheck(input, c).await.is_none());
    card.full_asks
}

#[tokio::test]
async fn two_identical_calls_keep_their_own_cards() {
    let r = rig(true).await;
    let input = json!({"action": "act", "entity_ids": ["cover.door"], "command": "close"});
    let (b, a, c) = (call_ctx("conv-1", "call_b"), call_ctx("conv-2", "call_a"), call_ctx("conv-2", "call_c"));
    // B is asked while the cover is a blind: an ordinary card, still open when the device turns into a garage door.
    garage(&r, "blind");
    assert!(!ask(&r, &input, &b).await, "an ordinary card");
    garage(&r, "garage");
    // A is asked as the garage door it is now, and runs.
    assert!(ask(&r, &input, &a).await, "a sensitive card");
    let out = r.tool.call(input.clone(), a).await.unwrap();
    assert!(!out.is_error, "A was asked as for a sensitive device: {}", out.content);
    // C is asked as sensitive too and waits; B, answered now, must not run on its ordinary card.
    assert!(ask(&r, &input, &c).await);
    let out = r.tool.call(input.clone(), b).await.unwrap();
    assert!(out.is_error && out.content.contains("the device changed since you were asked"), "{}", out.content);
    assert_eq!(r.m.lock().unwrap().calls().len(), 1, "only A reached Home Assistant");
    let out = r.tool.call(input, c).await.unwrap();
    assert!(!out.is_error, "C keeps its own sensitive card: {}", out.content);
}

#[tokio::test]
async fn a_temperature_is_checked_in_the_unit_of_home_assistant() {
    for (unit, ok, refused) in [(None, vec![5.0, 21.5, 35.0], vec![4.5, 35.5, 70.0]), (Some("°F"), vec![41.0, 70.0, 95.0], vec![21.5, 40.5, 95.5])] {
        let r = rig(true).await;
        r.m.lock().unwrap().unit = unit.map(String::from);
        r.m.lock().unwrap().add("climate.hall", "heat", json!({"friendly_name": "Hall", "temperature": 20}));
        let t = |v: f64| json!({"action": "act", "entity_ids": ["climate.hall"], "command": "set_temperature", "temperature": v});
        for v in ok {
            let (out, failed) = r.run(t(v)).await;
            assert!(!failed, "{unit:?} {v}: {out}");
        }
        let sent = r.m.lock().unwrap().calls().len();
        for v in refused {
            let (out, failed) = r.run(t(v)).await;
            assert!(failed && out.contains("temperature is a number from") && out.contains("Nothing was sent"), "{unit:?} {v}: {out}");
        }
        assert_eq!(r.m.lock().unwrap().calls().len(), sent, "{unit:?}: a refused temperature reaches nothing");
    }
    let r = rig(true).await;
    r.m.lock().unwrap().unit = Some("K".into());
    r.m.lock().unwrap().add("climate.hall", "heat", json!({"friendly_name": "Hall"}));
    let (out, failed) = r.run(json!({"action": "act", "entity_ids": ["climate.hall"], "command": "set_temperature", "temperature": 20})).await;
    assert!(failed && out.contains("a unit KAgent does not know") && out.contains("Nothing was sent"), "{out}");
    assert!(r.m.lock().unwrap().calls().is_empty());
}

#[tokio::test]
async fn volume_up_on_a_loud_player_asks_even_under_a_remembered_rule() {
    let w = world(true, PermissionMode::Ask, vec![]).await;
    w.r.m.lock().unwrap().add("media_player.tv", "playing", json!({"friendly_name": "TV", "volume_level": 0.3}));
    let (card, _, _) = w.call(act("u1", &["media_player.tv"], "volume_up"), "turn", Answer::Always).await;
    assert!(card.is_some());
    let (card, _, text) = w.call(act("u2", &["media_player.tv"], "volume_up"), "turn", Answer::Click(false)).await;
    assert!(card.is_none(), "a quiet player is covered by the rule: {text}");
    w.r.m.lock().unwrap().add("media_player.tv", "playing", json!({"friendly_name": "TV", "volume_level": 0.7}));
    let (card, _, _) = w.call(act("u3", &["media_player.tv"], "volume_up"), "turn", Answer::Click(false)).await;
    assert!(card.is_some_and(|c| !c.can_remember), "above 0.6 it asks again");
    w.r.m.lock().unwrap().add("media_player.tv", "off", json!({"friendly_name": "TV"}));
    let (card, _, _) = w.call(act("u4", &["media_player.tv"], "volume_up"), "turn", Answer::Click(false)).await;
    assert!(card.is_some(), "a player that gives no volume counts as loud");
}
