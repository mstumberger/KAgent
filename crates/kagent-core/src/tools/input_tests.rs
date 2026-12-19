//! `input` never clicks or types into KAgent's own window (time-tracker.md section 13.7.1), against a fake desktop.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::platform::own_window::fake::{FakeDesk, OTHER, OWN};
use crate::platform::own_window::{REFUSED, REFUSED_UNKNOWN};

fn ctx() -> ToolContext {
    ToolContext::standalone(Duration::from_secs(5), 16_000)
}

async fn go(desk: &Arc<FakeDesk>, input: serde_json::Value) -> ToolOutput {
    Input::with_desk(desk.clone()).call(input, ctx()).await.unwrap()
}

#[tokio::test]
async fn a_click_that_lands_on_kagents_window_is_refused_after_the_move_and_nothing_clicks() {
    let mut d = FakeDesk::x11();
    d.pointer = Some(OWN.into());
    let d = Arc::new(d);
    let out = go(&d, json!({"action": "click", "x": 900, "y": 700})).await;
    assert!(out.is_error && out.content.contains(REFUSED), "{}", out.content);
    assert_eq!(d.ran(), vec![vec!["xdotool", "mousemove", "--sync", "900", "700"]], "the pointer moved, nothing was clicked");
    assert!(d.inputs().is_empty());
}

#[tokio::test]
async fn a_click_on_another_window_is_made() {
    let d = Arc::new(FakeDesk::x11());
    let out = go(&d, json!({"action": "click", "x": 10, "y": 20, "button": "right"})).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(d.inputs(), vec![vec!["xdotool", "click", "3"]]);
}

#[tokio::test]
async fn keys_for_a_window_named_like_kagent_are_refused_before_anything_runs() {
    let d = Arc::new(FakeDesk::x11().find(&["--name", "KAgent"], &[OWN]));
    for action in [json!({"action": "type", "text": "y", "window": "KAgent", "enter": true}), json!({"action": "key", "keys": "Return", "window": "KAgent"})] {
        let out = go(&d, action).await;
        assert!(out.is_error && out.content.contains(REFUSED), "{}", out.content);
    }
    assert!(d.ran().is_empty(), "not even the activation: {:?}", d.ran());
}

#[tokio::test]
async fn keys_without_a_window_go_nowhere_while_kagent_is_the_active_window() {
    let mut d = FakeDesk::x11();
    d.active = Some(OWN.into());
    let d = Arc::new(d);
    let out = go(&d, json!({"action": "key", "keys": "Return"})).await;
    assert!(out.is_error && out.content.contains(REFUSED), "{}", out.content);
    assert!(d.inputs().is_empty());
}

#[tokio::test]
async fn an_activation_that_left_kagent_active_types_nothing() {
    let mut d = FakeDesk::x11().find(&["--name", "bash"], &[OTHER]);
    d.active = Some(OWN.into());
    let d = Arc::new(d);
    let out = go(&d, json!({"action": "type", "text": "hello", "window": "bash"})).await;
    assert!(out.is_error && out.content.contains(REFUSED), "{}", out.content);
    assert_eq!(d.ran(), vec![vec!["xdotool", "windowactivate", "--sync", OTHER]], "activated by its id, then checked");
}

#[tokio::test]
async fn typing_into_another_window_by_its_id_works() {
    let d = Arc::new(FakeDesk::x11().find(&["--name", "bash"], &[OTHER]));
    let out = go(&d, json!({"action": "type", "text": "ls", "window": "bash", "enter": true})).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(d.ran(), vec![
        vec!["xdotool", "windowactivate", "--sync", OTHER],
        vec!["xdotool", "type", "--delay", "8", "--", "ls"],
        vec!["xdotool", "sleep", "0.5", "key", "Return"],
    ]);
}

#[tokio::test]
async fn where_a_click_lands_cannot_be_read_and_the_confirmation_is_open_refused() {
    let mut d = FakeDesk::x11();
    d.pointer = None;
    d.confirm = true;
    let d = Arc::new(d);
    let out = go(&d, json!({"action": "click", "x": 1, "y": 2})).await;
    assert!(out.is_error && out.content.contains(REFUSED_UNKNOWN), "{}", out.content);
    assert!(out.content.contains("windows activate"), "the refusal says how to go on: {}", out.content);
    assert!(d.inputs().is_empty());
}

#[tokio::test]
async fn on_wayland_a_click_or_a_key_is_refused_while_kagent_is_active_or_its_confirmation_is_open() {
    let wayland = |active: Option<&str>, known: bool, confirm: bool| {
        let mut d = FakeDesk::x11();
        d.session = Session::Wayland;
        d.active = active.map(String::from);
        d.active_known = known;
        d.confirm = confirm;
        Arc::new(d)
    };
    for (d, refused, why) in [
        (wayland(Some(OWN), true, false), true, "KAgent is active"),
        (wayland(Some(OTHER), true, true), true, "the confirmation is open, the pointer is not known"),
        (wayland(None, false, true), true, "KDE Wayland: nothing known, the confirmation is open"),
        (wayland(Some(OTHER), true, false), false, "another window is active, no confirmation"),
    ] {
        let out = go(&d, json!({"action": "click"})).await;
        assert_eq!(out.is_error, refused, "{why}: {}", out.content);
        assert_eq!(d.ran().is_empty(), refused, "{why}");
    }
    let d = wayland(Some(OWN), true, false);
    assert!(go(&d, json!({"action": "type", "text": "y"})).await.is_error, "keys into the active KAgent window");
    assert!(!go(&d, json!({"action": "move", "x": 5, "y": 5})).await.is_error, "a move alone is allowed");
}

#[test]
fn the_steps_activate_by_id_move_then_act() {
    let st = input_steps(&json!({"action": "click", "x": 3, "y": 4, "window": "Signal"}), Some("55")).unwrap();
    assert_eq!(st.before, vec!["windowactivate", "--sync", "55", "mousemove", "--sync", "3", "4"]);
    assert_eq!((st.lands, st.act), (Lands::Pointer, vec!["click".to_string(), "1".into()]));
    let st = input_steps(&json!({"action": "scroll", "amount": 2}), None).unwrap();
    assert_eq!((st.before.len(), st.lands, st.act), (0, Lands::Pointer, vec!["click".to_string(), "--repeat".into(), "2".into(), "5".into()]));
    let st = input_steps(&json!({"action": "move", "x": 3, "y": 4}), None).unwrap();
    assert_eq!((st.lands, st.act.len()), (Lands::Nowhere, 0));
}

/// Second security review, 1: `alt+Tab Return` switches to KAgent's window with its first combo; the second is checked where it lands and
/// never pressed. Each combo is its own command.
#[tokio::test]
async fn a_combo_that_switches_to_kagents_window_stops_the_next_one_on_x11_and_wayland() {
    for session in [Session::X11, Session::Wayland] {
        let mut d = FakeDesk::x11();
        d.session = session;
        d.key_switches_to = Some(OWN.into());
        let d = Arc::new(d);
        let out = go(&d, json!({"action": "key", "keys": "alt+Tab Return"})).await;
        assert!(out.is_error && out.content.contains(REFUSED), "{session:?}: {}", out.content);
        assert_eq!(d.inputs().len(), 1, "{session:?}: only the first combo was pressed: {:?}", d.inputs());
        assert!(d.inputs()[0].iter().all(|w| w != "Return" && w != "28:1"), "{session:?}: {:?}", d.inputs());
    }
    let d = Arc::new(FakeDesk::x11());
    assert!(!go(&d, json!({"action": "key", "keys": "ctrl+a ctrl+c"})).await.is_error);
    assert_eq!(d.inputs(), vec![vec!["xdotool", "key", "--", "ctrl+a"], vec!["xdotool", "key", "--", "ctrl+c"]], "one command per combo");
}

/// Second security review, 3: `type` text that writes a worklog or runs an input program is refused before anything runs.
#[tokio::test]
async fn typed_text_is_held_to_the_shell_rules() {
    let d = Arc::new(FakeDesk::x11());
    for (text, why) in [("acli jira workitem worklog delete --key KA-1 --id 5", crate::safety::worklog::REFUSED), ("xdotool key Return", crate::safety::desk_input::REFUSED)] {
        let out = go(&d, json!({"action": "type", "text": text, "enter": true})).await;
        assert!(out.is_error && out.content == why, "{text}: {}", out.content);
    }
    assert!(d.ran().is_empty(), "nothing ran");
}

/// Security review of the push step, 3: while a run's push card waits for the owner's click, a click of a model that lands where nobody
/// can say (Wayland's pointer) is refused, as with an open confirmation; once the card is answered, it is made.
#[tokio::test]
async fn on_wayland_a_click_is_refused_while_a_push_card_waits() {
    let id = "push:run_inp00001:T1";
    let card: Arc<crate::platform::own_window::Standing> = Arc::new(move || vec![id.to_string()]);
    crate::platform::own_window::add_standing(&card);
    let desk = || {
        let mut d = FakeDesk::x11();
        d.session = Session::Wayland;
        d.active = Some(OTHER.into());
        d.standing = Some(id.into());
        Arc::new(d)
    };
    let d = desk();
    let out = go(&d, json!({"action": "click"})).await;
    assert!(out.is_error && out.content.contains("a push card of run run_inp00001 (task T1) waits"), "{}", out.content);
    assert!(d.inputs().is_empty(), "nothing was clicked");
    drop(card);
    let d = desk();
    let out = go(&d, json!({"action": "click"})).await;
    assert!(!out.is_error, "the card was answered: {}", out.content);
}

/// Second security review 2: when only a waiting push card guards the window, the refusal names the run and the page, and does not tell
/// the model to activate another window (that cannot help).
#[tokio::test]
async fn a_click_refused_for_a_waiting_card_names_the_run_and_does_not_send_the_model_elsewhere() {
    let id = "push:run_inp00002:T4";
    let card: Arc<crate::platform::own_window::Standing> = Arc::new(move || vec![id.to_string()]);
    crate::platform::own_window::add_standing(&card);
    let mut d = FakeDesk::x11();
    d.session = Session::Wayland;
    d.active = Some(OTHER.into());
    d.standing = Some(id.into());
    let d = Arc::new(d);
    let out = go(&d, json!({"action": "click"})).await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("a push card of run run_inp00002 (task T4) waits for the owner") && out.content.contains("run's page"), "{}", out.content);
    assert!(!out.content.contains("windows activate"), "{}", out.content);
    assert!(d.inputs().is_empty());
}

/// S1: the hotkey of KAgent's Talk is refused before anything runs, in any spelling, also as the pieces of one `keys` text.
#[tokio::test]
async fn the_hotkey_of_talk_is_refused_and_nothing_is_typed() {
    let d = Arc::new(FakeDesk::x11());
    for keys in ["super+space", "Meta+Space", "space+Super_L", "super space", "super+alt+space", "0xffeb+0x20"] {
        let out = go(&d, json!({"action": "key", "keys": keys})).await;
        assert!(out.is_error && out.content.contains("starts KAgent's Talk"), "{keys}: {}", out.content);
    }
    assert!(d.inputs().is_empty() && d.ran().is_empty(), "nothing ran");
    let out = go(&d, json!({"action": "key", "keys": "ctrl+c"})).await;
    assert!(!out.content.contains("starts KAgent's Talk"), "{}", out.content);
}
