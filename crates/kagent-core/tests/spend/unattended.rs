//! Turns nobody attends never ask and never wait (spend.md section 4): a scheduled task, Telegram, a subagent of a task; a subagent
//! of an attended chat asks through its parent's conversation and spends for it; a model the guard cannot see is sent with one note.

use kagent_core::permission::ApprovalDecision;
use kagent_core::protocol::{TurnStatus, Via};
use kagent_core::session::SessionOrigin;

use super::rig::*;
use super::{guarded, text};

/// The turn ends at once with a stored message, no card is made and nothing is sent.
async fn ends_unasked(r: &super::common::Rig, session: &str, via: Via, responder: &Responder, words: &str) {
    r.agent.send(session, "work".into(), via).await.unwrap();
    let done = r.agent.wait_idle(session).await;
    let error = done.error.unwrap_or_default();
    assert_eq!(done.status, TurnStatus::Failed, "{via:?}");
    assert!(error.contains(words), "{via:?}: {error}");
    assert!(r.broker.pending().is_empty() && responder.cards.lock().unwrap().is_empty(), "{via:?}: no card is ever made");
    assert!(r.model.requests.lock().unwrap().is_empty(), "{via:?}: nothing was sent");
    let stored = r.store.load_messages(session).await.unwrap();
    assert_eq!(stored.last().map(|m| m.content.as_str()), Some(error.as_str()), "{via:?}: the conversation says why");
}

#[tokio::test]
async fn a_task_and_telegram_stop_where_a_chat_would_ask() {
    let (r, spend) = guarded(vec![], 30_000).await;
    spend.price("fake::test", per_m(8));
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::AllowOnce]);
    let task = r.store.create_with("nightly", SessionOrigin::Task, None).await.unwrap().id;
    ends_unasked(&r, &task, Via::Task, &responder, "nobody can answer here").await;
    let telegram = r.store.create_with("tg", SessionOrigin::Telegram, None).await.unwrap().id;
    ends_unasked(&r, &telegram, Via::Telegram, &responder, "nobody can answer here").await;
    // Telegram's words into a chat conversation: the owner is not at the desk either.
    ends_unasked(&r, &r.session, Via::Telegram, &responder, "nobody can answer here").await;
    let alert = r.store.create_with("alert", SessionOrigin::Alert, None).await.unwrap().id;
    ends_unasked(&r, &alert, Via::Text, &responder, "nobody can answer here").await;
}

#[tokio::test]
async fn an_unattended_turn_at_a_cap_ends_at_once() {
    let (r, spend) = guarded(vec![], 40_000).await;
    spend.price("fake::test", per_m(2));
    let task = r.store.create_with("nightly", SessionOrigin::Task, None).await.unwrap().id;
    spend.spent_in(&task, 1_950_000, 1_950_000);
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![]);
    ends_unasked(&r, &task, Via::Task, &responder, "per conversation per day").await;
}

#[tokio::test]
async fn a_subagent_of_a_task_stops_and_one_of_a_chat_asks_through_its_parent_and_spends_for_it() {
    let (r, spend) = guarded(vec![text("child done")], 30_000).await;
    spend.price("fake::test", per_m(8));
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::AllowOnce]);
    let task = r.store.create_with("nightly", SessionOrigin::Task, None).await.unwrap().id;
    let of_task = r.store.create_with("child", SessionOrigin::Subagent, Some(task)).await.unwrap().id;
    ends_unasked(&r, &of_task, Via::Agent, &responder, "nobody can answer here").await;

    let of_chat = r.store.create_with("child", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id;
    r.agent.send(&of_chat, "job".into(), Via::Agent).await.unwrap();
    assert_eq!(r.agent.wait_idle(&of_chat).await.status, TurnStatus::Completed);
    let cards = responder.spend_cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].session_id, of_chat, "the card is the child's, shown like its other approvals");
    assert_eq!(spend.answered.lock().unwrap().clone(), vec![(r.session.clone(), "fake::test".to_string())], "the child spends for the conversation at the top");
}

#[tokio::test]
async fn a_model_without_a_price_is_sent_unasked_and_the_conversation_gets_one_note_a_day() {
    let (r, _spend) = guarded(vec![text("one"), text("two")], 30_000).await;
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![]);
    r.agent.set_model_choice(&r.session, Some("none::x".into()), None).await.unwrap();
    for q in ["first", "second"] {
        r.agent.send(&r.session, q.into(), Via::Text).await.unwrap();
        assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);
    }
    assert!(responder.cards.lock().unwrap().is_empty() && r.model.requests.lock().unwrap().len() == 2);
    let notes = r.store.load_messages(&r.session).await.unwrap().iter().filter(|m| m.content.contains("no price is set for none::x: the spend guard cannot see it")).count();
    assert_eq!(notes, 1, "once a day, not once a request");
    let totals = r.store.meta(&r.session).await.unwrap().tokens.unwrap();
    assert_eq!((totals.unpriced, totals.spent.is_empty()), (2, true), "an unknown cost is counted as unknown, never as 0");
}
