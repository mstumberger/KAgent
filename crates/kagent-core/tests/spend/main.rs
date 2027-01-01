//! spend.md section 7 with the scripted model and fixed prices: the ask rule (asks once, then covers three times the estimate, then
//! asks again; never across turns), Summarize first, Cancel, the switch card, each cap, and the cost of a request in the context view.
//! `unattended.rs` has the turns nobody attends, a subagent, and a model the guard cannot see; `rig.rs` the fake prices and caps.

#[path = "../common/mod.rs"]
mod common;
mod rig;
mod unattended;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use kagent_core::model::ModelResponse;
use kagent_core::permission::ApprovalDecision;
use kagent_core::protocol::{Role, TurnStatus, Via};
use rig::*;

pub fn text(t: &str) -> ModelResponse {
    ModelResponse { text: t.into(), ..Default::default() }
}

pub fn calls(id: &str) -> ModelResponse {
    ModelResponse { tool_calls: vec![call(id, "probe_a")], ..Default::default() }
}

/// A rig whose requests are about `tokens` estimated tokens, with the fake guard set.
pub async fn guarded(script: Vec<ModelResponse>, tokens: usize) -> (Rig, Arc<FakeSpend>) {
    let mut cfg = config();
    cfg.system_prompt = prompt_of(tokens).into();
    let r = rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
    let spend = FakeSpend::new();
    r.agent.set_spend(spend.clone());
    (r, spend)
}

/// Polls until `f` holds (at most 5 s).
pub async fn until(f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the condition never held");
}

#[tokio::test]
async fn it_asks_once_a_send_covers_three_times_the_estimate_then_it_asks_again_and_never_across_turns() {
    // About 30,000 tokens at 8 USD per million: 0.24, over the line of 0.20.
    let (r, spend) = guarded(vec![calls("c1"), calls("c2"), text("done"), text("again")], 30_000).await;
    spend.sequence.lock().unwrap().extend([per_m(8), per_m(8), per_m(30)]);
    spend.price("fake::test", per_m(8));
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::AllowOnce, ApprovalDecision::AllowAlways, ApprovalDecision::AllowOnce]);
    r.agent.send(&r.session, "build it".into(), Via::Text).await.unwrap();
    let done = r.agent.wait_idle(&r.session).await;
    assert_eq!(done.status, TurnStatus::Completed, "{:?}", done.error);
    let cards = responder.spend_cards();
    // The first request asks; the second (the same size) is covered; the third (30 USD per million: 0.9, over 3 x 0.24) asks again.
    assert_eq!((r.model.requests.lock().unwrap().len(), cards.len()), (3, 2));
    assert!(cards[0].reason.starts_with("This request sends about 30,") && cards[0].reason.contains("to fake::test: about 0.24 USD."), "{}", cards[0].reason);
    assert!(!cards[0].can_remember && cards[0].tool == "spend");
    // The next turn asks again: an answer is never kept beyond its turn ("Always" too).
    r.agent.send(&r.session, "and again".into(), Via::Text).await.unwrap();
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);
    assert_eq!(responder.spend_cards().len(), 3);
}

#[tokio::test]
async fn summarize_first_compacts_and_then_sends_without_asking_again() {
    let (r, spend) = guarded(vec![text("one"), text("SUMMARY of the first exchange"), text("two")], 30_000).await;
    spend.sequence.lock().unwrap().push_back(per_m(0));
    spend.price("fake::test", per_m(8));
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::Answer { answer: serde_json::json!({"choice": "summarize"}) }]);
    r.agent.send(&r.session, "first".into(), Via::Text).await.unwrap();
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed, "a free request is not asked about");
    r.agent.send(&r.session, "second".into(), Via::Text).await.unwrap();
    let done = r.agent.wait_idle(&r.session).await;
    assert_eq!(done.status, TurnStatus::Completed, "{:?}", done.error);
    let requests = r.model.requests.lock().unwrap().clone();
    assert_eq!((requests.len(), responder.spend_cards().len()), (3, 1), "one card, the summary request, then the request itself");
    assert!(requests[2][0].content.starts_with("Conversation so far") && requests[2][0].content.contains("SUMMARY of the first exchange"), "{:?}", requests[2][0].content);
    assert_eq!(r.store.meta(&r.session).await.unwrap().summary.as_deref(), Some("SUMMARY of the first exchange"));
}

#[tokio::test]
async fn cancel_ends_the_turn_with_the_reason_and_nothing_is_sent() {
    let (r, spend) = guarded(vec![text("never")], 30_000).await;
    spend.price("fake::test", per_m(8));
    let _responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::Deny { reason: Some("too much".into()) }]);
    r.agent.send(&r.session, "build it".into(), Via::Text).await.unwrap();
    let done = r.agent.wait_idle(&r.session).await;
    assert_eq!(done.status, TurnStatus::Failed);
    let error = done.error.unwrap_or_default();
    assert!(error.contains("the owner cancelled a request of about 30,") && error.contains("(too much)"), "{error}");
    assert!(r.model.requests.lock().unwrap().is_empty(), "no request was sent");
    let stored = r.store.load_messages(&r.session).await.unwrap();
    let last = stored.last().unwrap();
    assert_eq!((last.role, last.content.as_str()), (Role::Assistant, error.as_str()), "the conversation says why");
    assert!(done.text.contains("Not sent"), "and the turn's text has it");
}

#[tokio::test]
async fn a_switch_of_a_long_conversation_to_a_priced_model_asks_at_once_and_send_covers_its_first_request() {
    let (r, spend) = guarded(vec![text("ok")], 60_000).await;
    spend.price("fake::big", per_m(8));
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::AllowOnce]);
    r.agent.set_model_choice(&r.session, Some("fake::big".into()), None).await.unwrap();
    r.agent.spend_on_switch(&r.session, (None, None));
    until(|| responder.spend_cards().len() == 1).await;
    assert!(r.model.requests.lock().unwrap().is_empty(), "the card comes before any request");
    assert!(responder.spend_cards()[0].reason.contains("to fake::big: about 0.48 USD"), "{}", responder.spend_cards()[0].reason);
    r.agent.send(&r.session, "go on".into(), Via::Text).await.unwrap();
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);
    assert_eq!(r.model.model_refs.lock().unwrap()[0].0, "fake::big");
    assert_eq!(responder.spend_cards().len(), 1, "the answer of the switch card covers the first request");
}

#[tokio::test]
async fn cancel_on_the_switch_card_puts_the_model_back_and_a_short_conversation_is_not_asked() {
    let (r, spend) = guarded(vec![], 60_000).await;
    spend.price("fake::big", per_m(8));
    let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![ApprovalDecision::Deny { reason: None }]);
    r.agent.set_model_choice(&r.session, Some("fake::big".into()), None).await.unwrap();
    r.agent.spend_on_switch(&r.session, (None, None));
    let store = r.store.clone();
    let session = r.session.clone();
    until(|| responder.spend_cards().len() == 1).await;
    for _ in 0..500 {
        if store.meta(&session).await.unwrap().model.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(store.meta(&session).await.unwrap().model, None, "Cancel puts the choice back");

    let (short, spend) = guarded(vec![], 1_000).await;
    spend.price("fake::big", per_m(8));
    let responder = respond(short.events.resubscribe(), short.broker.clone(), vec![]);
    short.agent.set_model_choice(&short.session, Some("fake::big".into()), None).await.unwrap();
    short.agent.spend_on_switch(&short.session, (None, None));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(responder.spend_cards().is_empty(), "a context under 50,000 tokens asks nothing at the switch");
}

#[tokio::test]
async fn a_request_that_would_pass_a_cap_is_not_sent_and_the_turn_says_which_cap() {
    // About 40,000 tokens at 2 USD per million: 0.08, under the ask line.
    for (conversation, day, which) in [(1_950_000, 1_950_000, "per conversation per day"), (0, 4_950_000, "5.00 USD per day")] {
        let (r, spend) = guarded(vec![text("never")], 40_000).await;
        spend.price("fake::test", per_m(2));
        spend.spent_in(&r.session, conversation, day);
        let responder = respond(r.events.resubscribe(), r.broker.clone(), vec![]);
        r.agent.send(&r.session, "go".into(), Via::Text).await.unwrap();
        let done = r.agent.wait_idle(&r.session).await;
        let error = done.error.unwrap_or_default();
        assert_eq!(done.status, TurnStatus::Failed);
        assert!(error.contains(which) && error.contains("spent today") && error.contains("Settings -> Usage"), "{error}");
        assert!(r.model.requests.lock().unwrap().is_empty() && responder.cards.lock().unwrap().is_empty(), "nothing sent, nothing asked");
    }
}

#[tokio::test]
async fn near_a_cap_the_last_request_answers_without_tools_and_the_turn_ends_with_the_cap() {
    let (r, spend) = guarded(vec![ModelResponse { text: "where it stands".into(), ..calls("c1") }], 40_000).await;
    spend.price("fake::test", per_m(2));
    // 1.85 spent: one request of 0.08 fits, two would not.
    spend.spent_in(&r.session, 1_850_000, 1_850_000);
    r.agent.send(&r.session, "go".into(), Via::Text).await.unwrap();
    let done = r.agent.wait_idle(&r.session).await;
    assert_eq!(done.status, TurnStatus::Failed);
    assert!(done.error.as_deref().unwrap_or_default().starts_with("stopped before the spend cap of 2.00 USD per conversation per day"), "{:?}", done.error);
    assert_eq!(r.model.declared.lock().unwrap()[0], Vec::<String>::new(), "the last request offers no tools");
    let sent = r.model.requests.lock().unwrap()[0].clone();
    assert!(sent.last().unwrap().content.contains("This is the last model request of this turn"), "{:?}", sent.last());
    assert_eq!(r.model.requests.lock().unwrap().len(), 1, "a tool call in the last answer is not run");
    assert_eq!(r.store.load_messages(&r.session).await.unwrap().last().map(|m| m.content.clone()), Some("where it stands".to_string()), "its answer is stored");
}

#[tokio::test]
async fn every_answer_is_charged_to_the_conversation_and_shown_in_its_totals() {
    let (r, spend) = guarded(vec![text("cheap")], 100).await;
    spend.price("fake::test", per_m(1));
    r.agent.send(&r.session, "hi".into(), Via::Text).await.unwrap();
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);
    assert_eq!(spend.answered.lock().unwrap().clone(), vec![(r.session.clone(), "fake::test".to_string())]);
    let totals = r.store.meta(&r.session).await.unwrap().tokens.unwrap();
    assert_eq!((totals.spent.get("USD").copied(), totals.unpriced), (Some(10_000), 0));
    let view = r.agent.context_usage(&r.session).await.unwrap();
    assert_eq!(view.cost.and_then(|c| c.micro), Some(10_000), "this request's cost is in the view");
}
