//! The limits of one conversation (media.md section 8.8) against the fake image server: the count of calls, the cost, the toast, the raise.

use kagent_core::protocol::AgentEvent;
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use kagent_providers::price::{Price, Unit};
use serde_json::{json, Value};

use super::image::CreateImage;
use super::tests::{rig, Rig};

async fn call_in(r: &Rig, session: &str, input: Value) -> ToolOutput {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = session.to_string();
    CreateImage::new(r.cell.clone()).call(input, c).await.unwrap()
}

fn price(r: &Rig, amount: &str) {
    r.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().capabilities.price = Some(Price::new(Unit::Image, amount, "USD").unwrap())).unwrap();
}

fn set(r: &Rig, patch: Value) {
    r.media.settings.write().unwrap().patch(json!({"media": patch})).unwrap();
}

fn sent(r: &Rig) -> usize {
    r.fake.requests().iter().filter(|s| s.path.ends_with("/images/generations")).count()
}

#[tokio::test]
async fn the_count_limit_refuses_the_next_call_before_it_is_sent_and_counts_free_calls() {
    let r = rig().await;
    price(&r, "0");
    set(&r, json!({"maxPerConversation": 2}));
    let me = r.session.clone();
    assert!(!call_in(&r, &me, json!({"prompt": "a"})).await.is_error);
    assert!(!call_in(&r, &me, json!({"prompt": "b"})).await.is_error);
    let out = call_in(&r, &me, json!({"prompt": "c"})).await;
    assert!(out.is_error && out.content.contains("this conversation has made 2 pictures and sounds, which is the limit of 2 the owner set"), "{}", out.content);
    assert!(out.content.contains("Next: tell the owner") && out.content.contains("a new conversation"), "{}", out.content);
    assert_eq!(sent(&r), 2, "the provider never saw the third");
    // another conversation has its own count
    assert!(!call_in(&r, "other", json!({"prompt": "d"})).await.is_error);
    // a raise opens room in the stopped conversation
    set(&r, json!({"maxPerConversation": 3}));
    assert!(!call_in(&r, &me, json!({"prompt": "e"})).await.is_error);
    set(&r, json!({"maxPerConversation": null}));
    assert!(!call_in(&r, &me, json!({"prompt": "f"})).await.is_error, "no limit");
}

#[tokio::test]
async fn a_call_that_gave_nothing_is_not_counted() {
    let r = rig().await;
    price(&r, "0");
    set(&r, json!({"maxPerConversation": 1}));
    let good = super::fake::b64_answer(1, 64, 48);
    r.fake.say(503, "{}");
    let me = r.session.clone();
    assert!(call_in(&r, &me, json!({"prompt": "a"})).await.is_error);
    r.fake.say(200, &good);
    assert!(!call_in(&r, &me, json!({"prompt": "b"})).await.is_error, "the failed call did not use the one allowed");
}

#[tokio::test]
async fn a_refusal_of_the_money_gives_the_count_back() {
    let r = rig().await;
    price(&r, "0.04");
    set(&r, json!({"maxPerConversation": 1, "budgets": {"USD": {"day": "0.05"}}}));
    let me = r.session.clone();
    assert!(call_in(&r, &me, json!({"prompt": "a", "n": 2})).await.is_error, "0.08 passes the day's 0.05");
    assert!(!call_in(&r, &me, json!({"prompt": "b"})).await.is_error, "the refused call was not counted");
}

#[tokio::test]
async fn the_cost_limit_is_per_conversation_and_checked_after_the_day_and_the_month() {
    let r = rig().await;
    price(&r, "0.04");
    set(&r, json!({"budgets": {"USD": {"day": "1.00", "month": "10.00", "conversation": "0.10"}}}));
    let me = r.session.clone();
    assert!(!call_in(&r, &me, json!({"prompt": "a", "n": 2})).await.is_error);
    let out = call_in(&r, &me, json!({"prompt": "b", "n": 2})).await;
    assert!(out.is_error && out.content.starts_with("not done: the media budget of 0.10 USD for this conversation would be passed: 0.08 USD is spent in it (0.08 USD of it estimated), 0.02 USD is left and this call is estimated at 0.08 USD."), "{}", out.content);
    assert_eq!(sent(&r), 1);
    assert!(!call_in(&r, "other", json!({"prompt": "c", "n": 2})).await.is_error, "a second conversation is untouched");
    set(&r, json!({"budgets": {"USD": {"conversation": "0.20"}}}));
    assert!(!call_in(&r, &me, json!({"prompt": "d", "n": 2})).await.is_error, "a raise applies to the next call");
    // the day's limit still speaks first when both are passed
    set(&r, json!({"budgets": {"USD": {"day": "0.20", "conversation": "0.20"}}}));
    let out = call_in(&r, &me, json!({"prompt": "e", "n": 2})).await;
    assert!(out.content.contains("the daily media budget"), "{}", out.content);
}

#[tokio::test]
async fn the_owner_gets_one_toast_per_conversation_and_limit() {
    let r = rig().await;
    let (tx, mut rx) = tokio::sync::broadcast::channel(16);
    let _ = r.media.events.set(tx);
    price(&r, "0");
    set(&r, json!({"maxPerConversation": 1}));
    let me = r.session.clone();
    assert!(!call_in(&r, &me, json!({"prompt": "a"})).await.is_error);
    assert!(call_in(&r, &me, json!({"prompt": "b"})).await.is_error);
    let AgentEvent::Notice { level, text, key, session_id, .. } = rx.try_recv().expect("a notice") else { panic!("a notice") };
    assert_eq!(level, "warn");
    assert_eq!(key.as_deref(), Some(format!("media:conversation:{me}:count").as_str()));
    assert_eq!(session_id.as_deref(), Some(me.as_str()));
    assert!(text.starts_with("Media limit of this conversation reached: ") && text.ends_with("Raise it in Settings -> Models -> Media and recipes."), "{text}");
    assert!(rx.try_recv().is_err(), "one notice for one refusal");
}
