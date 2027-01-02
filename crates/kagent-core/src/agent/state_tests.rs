//! Unit tests of the session state; moved from agent/state.rs.

use super::*;

fn state() -> SessionState {
    let now = chrono::Utc::now();
    SessionState::new(
        SessionMeta {
            id: "s".into(),
            title: String::new(),
            created_at: now,
            updated_at: now,
            message_count: 0,
            origin: Default::default(),
            parent: None,
            summary: None,
            summary_upto: None,
            todo: Vec::new(),
            planning: false,
            workflow: None,
            approved_plan: None, goal: None,
            coder: None,
            model: None,
            reasoning_level: None,
            project: None,
            pinned: false,
            images_notice_shown: false,
            archived: false,
            renamed: false,
            imported: None,
            task: None,
            record_for_tests: false,
            last_turn: None,
            tokens: None,
            forked_from: None,
            context_off: None,
        },
        vec![],
    )
}

/// A text is written into an idle conversation: a turn the owner starts just then waits for the end of that, and is not lost.
#[tokio::test]
async fn no_turn_starts_while_a_session_is_claimed() {
    let input = |text: &str| TurnInput { text: text.into(), via: Via::Text, system_suffix: None, images: Vec::new(), resume: false, after_limit: false, by_owner: true, remote: None, words: None, diagram_edit: None };
    let s = state();
    assert!(s.claim() && !s.is_idle() && !s.claim(), "one at a time");
    assert!(matches!(s.take(&input("of the owner")), Taken::Queued) && s.take_idle(&input("x")).is_none());
    let (next, _) = s.release().expect("its turn starts now");
    assert!(next.text == "of the owner" && !s.claim(), "a turn runs");
    assert!(s.settle(TurnResult::failed("the result")).is_none());
    assert!(s.claim() && s.release().is_none() && s.is_idle());
    assert_eq!(s.settled.borrow().as_ref().unwrap().error.as_deref(), Some("the result"), "the last turn is still the last");
}

#[test]
fn settle_hands_the_queue_to_a_new_turn_without_an_idle_gap() {
    use crate::protocol::TurnStatus;

    let input = |text: &str, via: Via, suffix: Option<&str>| TurnInput {
        text: text.into(),
        via,
        system_suffix: suffix.map(str::to_string),
        images: Vec::new(),
        resume: false,
        after_limit: false,
        by_owner: false, diagram_edit: None,
        remote: None, words: None,
    };
    let s = state();
    assert!(s.is_idle());
    let Taken::Turn(first) = s.take(&input("one", Via::Text, None)) else { panic!("nothing runs, so the input starts a turn") };
    assert!(!s.is_idle());
    assert!(matches!(s.take(&input("two", Via::Task, Some("skill block"))), Taken::Queued), "an input sent during a turn is queued");

    let (next, token) = s.settle(TurnResult::failed("first")).expect("the queued input starts the next turn");
    assert_eq!((next.text.as_str(), next.via), ("two", Via::Task));
    assert_eq!(next.system_suffix.as_deref(), Some("skill block"), "the queued input keeps the block of its turn");
    assert!(!s.is_idle(), "the queue goes straight into a new turn");
    first.cancel();
    assert!(!token.is_cancelled(), "the new turn has a token of its own");

    // Both turns settled while nobody listened: a waiter that comes later still
    // gets the last result (found by the real-model run, missed by the first test).
    assert!(s.settle(TurnResult::failed("second")).is_none());
    assert!(s.is_idle());
    let mut settled = s.settled.subscribe();
    let last = settled.borrow_and_update().clone();
    assert_eq!(last.map(|r| (r.status, r.error)), Some((TurnStatus::Failed, Some("second".into()))), "the last turn's result, not the first's");
    assert!(!settled.has_changed().unwrap(), "nothing settled since, so a waiter keeps waiting");
}

#[test]
fn an_idle_session_starts_a_new_turn() {
    let s = state();
    let one = TurnInput { text: "one".into(), via: Via::Text, system_suffix: None, images: Vec::new(), resume: false, after_limit: false, by_owner: false, diagram_edit: None, remote: None, words: None };
    let Taken::Turn(_) = s.take(&one) else { panic!() };
    assert!(s.settle(TurnResult::failed("done")).is_none());
    assert!(s.is_idle());
    assert!(matches!(s.take(&one), Taken::Turn(_)));
    assert!(!s.is_idle());
}
