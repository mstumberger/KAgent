//! The marks of work nobody attends (`unattended.rs`): whose mark it is, and what holds after the owner's own turn and a restart.

use super::tests::call;
use super::*;

/// What a goal turn left running without a child (a background command, a local media job) wakes a turn that nobody attends either,
/// as often as it reports, until the owner's own turn.
#[test]
fn the_driver_takes_off_only_its_own_mark_and_a_turn_its_own() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    e.set_unattended("s", true);
    // A report started the next turn before the driver heard that its goal turn ended.
    e.turn_starts("s", TurnBy::Report);
    e.set_unattended("s", false);
    assert!(e.is_unattended("s") && e.mode_for("s") == PermissionMode::Ask, "the woken turn keeps its mark");
    e.turn_ends("s");
    assert!(!e.is_unattended("s") && e.after_unattended("s"));
    // What the stored conversation says holds in an engine that has seen nothing (after a restart).
    let fresh = PermissionEngine::new(PermissionMode::Full, vec![]);
    fresh.turn_starts("s", TurnBy::Report);
    assert!(!fresh.is_unattended("s"));
    fresh.remember_unattended("s");
    fresh.turn_starts("s", TurnBy::Report);
    assert!(fresh.is_unattended("s"));
}

#[test]
fn a_report_after_unattended_work_starts_an_unattended_turn_until_the_owners_own_turn() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    let asks = |session: &str| matches!(e.evaluate(session, "write_file", &call(false, true, false)), Decision::Ask { .. });
    e.turn_starts("goal", TurnBy::Other);
    e.set_unattended("goal", true);
    e.set_unattended("goal", false);
    assert!(!asks("goal"), "between turns nothing runs");
    for _ in 0..2 {
        e.turn_starts("goal", TurnBy::Report);
        assert!(asks("goal"));
    }
    // A goal turn that failed and is tried again is a goal turn still.
    e.turn_starts("goal", TurnBy::Other);
    assert!(asks("goal"));
    e.turn_starts("elsewhere", TurnBy::Other);
    assert!(!asks("elsewhere"), "a task in a conversation where nothing unattended ran is judged by the mode");
    e.turn_starts("goal", TurnBy::Owner);
    assert!(!asks("goal"));
    e.turn_starts("goal", TurnBy::Report);
    assert!(!asks("goal"), "what the owner's own turn started reports to him");
}

/// A turn that is unattended through a child alone: the owner's message took the conversation's mark off, then the child of the
/// goal turn reports. What that turn leaves, and its Retry, stay unattended, and the stored meta is told (`after_unattended`).
#[test]
fn a_turn_marked_through_a_child_marks_the_conversation_again() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    e.set_unattended("s", true);
    e.child_starts("s", "child");
    e.set_unattended("s", false);
    e.turn_starts("s", TurnBy::Owner);
    e.turn_ends("s");
    assert!(!e.after_unattended("s"));
    e.turn_starts("s", TurnBy::Report);
    assert!(e.is_unattended("s") && e.after_unattended("s"), "kept for a restart and for what this turn leaves");
    e.turn_ends("s");
    // Its Retry after a message was steered into it: not the owner's, and still unattended.
    e.turn_starts("s", TurnBy::Other);
    assert!(e.is_unattended("s"));
}
