//! Estimates and budgets (media.md section 8) against the fake image server: nothing is sent when a budget says no, a charged amount is
//! told from an estimated one, the day and the month turn over on an injected clock, unattended origins keep to the strict rule.
//! The fixtures (`usage.cost` in an image answer) are from documentation, not recorded.

use std::sync::{Arc, Mutex};

use chrono::{Local, TimeZone, Utc};
use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::session::SessionOrigin;
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use kagent_providers::price::{Price, Unit};
use serde_json::{json, Value};

use super::estimate::Estimate;
use super::fake::b64_answer;
use super::image::CreateImage;
use super::tests::{rig, rig_at, Rig};
use crate::web::guard::Unchecked;

fn ctx_in(session: &str) -> ToolContext {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = session.to_string();
    c
}

async fn call_in(r: &Rig, session: &str, input: Value) -> ToolOutput {
    CreateImage::new(r.cell.clone()).call(input, ctx_in(session)).await.unwrap()
}

async fn call(r: &Rig, input: Value) -> ToolOutput {
    call_in(r, &r.session.clone(), input).await
}

/// The owner types a price on the model (the dialog): 0.04 USD for each picture.
fn price_flux(r: &Rig, unit: Unit, amount: &str, currency: &str) {
    r.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().capabilities.price = Some(Price::new(unit, amount, currency).unwrap())).unwrap();
}

fn budget(r: &Rig, patch: Value) {
    r.media.settings.write().unwrap().patch(json!({"media": patch})).unwrap();
}

fn clock(r: &Rig, y: i32, mo: u32, d: u32, h: u32, mi: u32) -> Arc<Mutex<chrono::DateTime<Utc>>> {
    let now = Arc::new(Mutex::new(Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().with_timezone(&Utc)));
    let c = now.clone();
    r.media.usage.set_clock(Arc::new(move || *c.lock().unwrap()));
    now
}

fn sent(r: &Rig) -> usize {
    r.fake.requests().iter().filter(|s| s.path.ends_with("/images/generations")).count()
}

#[tokio::test]
async fn the_estimate_is_in_the_assessment_the_card_and_the_result() {
    let r = rig().await;
    let tool = CreateImage::new(r.cell.clone());
    let input = json!({"prompt": "a fox", "n": 2});
    // A local model with no price of the owner's is free: nothing about money anywhere (the list's price is for a cloud provider).
    let a = tool.assess(&input);
    assert!(!a.summary.contains("USD") && !a.summary.contains("unknown"), "{}", a.summary);
    // With his price it is an estimate, and a local call still has no card.
    price_flux(&r, Unit::Image, "0.04", "USD");
    budget(&r, json!({"budgets": {"USD": {"day": "2.00", "month": "20.00"}}}));
    let a = tool.assess(&input);
    assert!(a.summary.contains("estimated 0.08 USD for 2 pictures") && !a.needs_approval, "{}", a.summary);
    let preview = tool.preview(&input, &ctx_in(&r.session)).await.unwrap();
    assert!(preview.contains("Estimate: estimated 0.08 USD for 2 pictures.") && preview.contains("Budget left: 2.00 USD today, 20.00 USD this month"), "{preview}");
    r.fake.say(200, &b64_answer(2, 64, 48));
    let out = call(&r, input.clone()).await;
    assert!(!out.is_error && out.content.contains("\nestimated 0.08 USD.\n::artifact{"), "{}", out.content);
    let view = r.media.budget_view();
    assert_eq!(view["budgets"][0]["day"]["spent"], "0.08");
    assert_eq!(view["budgets"][0]["day"]["left"], "1.92");
    assert_eq!(view["budgets"][0]["day"]["estimated"], "0.08", "no provider said what it charged: the spend is marked as an estimate");
    let preview = tool.preview(&input, &ctx_in(&r.session)).await.unwrap();
    assert!(preview.contains("Budget left: 1.92 USD today, 19.92 USD this month"), "{preview}");
}

#[tokio::test]
async fn a_cloud_call_with_no_known_price_is_refused_when_any_budget_is_set() {
    let r = rig_at(Some("https://api.example.com/v1".into()), "sk-test-0123456789", Arc::new(Unchecked)).await;
    r.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().details = None).unwrap();
    // With any budget set the call is refused, before anything is sent; with none it would run after the card (not tried: no network).
    budget(&r, json!({"budgets": {"USD": {"day": "5"}}}));
    let out = call(&r, json!({"prompt": "x"})).await;
    assert!(out.is_error && out.content.contains("the price of flux (Pictures) is not known, so the media budget cannot be kept") && out.content.contains("type its price"), "{}", out.content);
    assert!(r.fake.requests().is_empty());
}


#[tokio::test]
async fn a_call_that_would_pass_the_budget_is_refused_before_it_is_sent() {
    let r = rig().await;
    price_flux(&r, Unit::Image, "0.04", "USD");
    budget(&r, json!({"budgets": {"USD": {"day": "0.10"}}}));
    assert!(!call(&r, json!({"prompt": "one", "n": 2})).await.is_error);
    assert_eq!(sent(&r), 1);
    let out = call(&r, json!({"prompt": "two", "n": 2})).await;
    assert!(out.is_error && out.content.starts_with("not done: the daily media budget of 0.10 USD would be passed: 0.08 USD is spent today (0.08 USD of it estimated), 0.02 USD is left and this call is estimated at 0.08 USD."), "{}", out.content);
    assert!(out.content.contains("Next: tell the owner") && out.content.contains("Settings -> Models -> Media and recipes") && out.content.contains("Do not try another model or a smaller call"), "{}", out.content);
    assert_eq!(sent(&r), 1, "the provider never saw the refused call");
    assert!(call(&r, json!({"prompt": "three", "n": 1})).await.is_error, "0.08 + 0.04 is 0.12, over 0.10");
    assert_eq!(sent(&r), 1);
}

#[tokio::test]
async fn the_month_is_checked_after_the_day_and_a_new_day_or_month_opens_room() {
    let r = rig().await;
    price_flux(&r, Unit::Image, "1.00", "USD");
    budget(&r, json!({"budgets": {"USD": {"day": "2", "month": "3"}}}));
    let now = clock(&r, 2026, 11, 30, 23, 58);
    assert!(!call(&r, json!({"prompt": "a", "n": 2})).await.is_error);
    let out = call(&r, json!({"prompt": "b"})).await;
    assert!(out.content.contains("the daily media budget of 2.00 USD would be passed: 2.00 USD is spent today"), "{}", out.content);
    // Past midnight: a new day, and a new month.
    *now.lock().unwrap() = Local.with_ymd_and_hms(2026, 12, 1, 0, 1, 0).unwrap().with_timezone(&Utc);
    assert!(!call(&r, json!({"prompt": "c", "n": 2})).await.is_error, "a new day and a new month start empty");
    // The next day: the day has room, December has 1 left of 3.
    *now.lock().unwrap() = Local.with_ymd_and_hms(2026, 12, 2, 9, 0, 0).unwrap().with_timezone(&Utc);
    let out = call(&r, json!({"prompt": "d", "n": 2})).await;
    assert!(out.content.contains("the monthly media budget of 3.00 USD would be passed: 2.00 USD is spent this month") && out.content.contains("1.00 USD is left"), "{}", out.content);
    assert!(!call(&r, json!({"prompt": "e", "n": 1})).await.is_error);
    assert_eq!(sent(&r), 3);
}

#[tokio::test]
async fn a_charged_amount_is_told_from_an_estimate_and_an_error_releases_the_hold() {
    let r = rig().await;
    price_flux(&r, Unit::Image, "0.04", "USD");
    budget(&r, json!({"budgets": {"USD": {"day": "1"}}}));
    // The provider says what it charged (FROM DOCUMENTATION, not recorded).
    let answer = b64_answer(1, 64, 48).replace("\"data\"", "\"usage\":{\"cost\":0.038},\"data\"");
    r.fake.say(200, &answer);
    let out = call(&r, json!({"prompt": "a"})).await;
    assert!(out.content.contains("\ncharged 0.038 USD.\n"), "{}", out.content);
    let view = r.media.budget_view();
    assert_eq!((view["budgets"][0]["day"]["spent"].as_str(), view["budgets"][0]["day"]["estimated"].as_str()), (Some("0.038"), Some("0.00")), "{view}");
    // A charge in another currency than the price's is not believed: the estimate stands.
    price_flux(&r, Unit::Image, "0.04", "EUR");
    let out = call(&r, json!({"prompt": "b"})).await;
    assert!(out.content.contains("\nestimated 0.04 EUR.\n"), "{}", out.content);
    // An error is not charged: the hold goes.
    r.fake.say(503, "{}");
    let out = call(&r, json!({"prompt": "c"})).await;
    assert!(out.is_error);
    assert_eq!(r.media.budget_view()["budgets"].as_array().unwrap().iter().find(|b| b["currency"] == "EUR").unwrap()["spentToday"], "0.04", "only the call that gave pictures counts");
}

#[tokio::test]
async fn two_calls_at_once_cannot_both_pass_a_budget_that_fits_one() {
    for _ in 0..5 {
        let r = rig().await;
        price_flux(&r, Unit::Image, "0.04", "USD");
        budget(&r, json!({"budgets": {"USD": {"day": "0.05"}}}));
        let (a, b) = tokio::join!(call(&r, json!({"prompt": "a"})), call(&r, json!({"prompt": "b"})));
        assert_eq!([a, b].iter().filter(|o| !o.is_error).count(), 1, "exactly one passes");
        assert_eq!(sent(&r), 1, "and the provider saw one");
    }
}

#[tokio::test]
async fn unattended_origins_need_a_budget_and_stay_inside_it() {
    for origin in [SessionOrigin::Task, SessionOrigin::Subagent, SessionOrigin::Run, SessionOrigin::Alert, SessionOrigin::Telegram, SessionOrigin::Mail] {
        let r = rig().await;
        price_flux(&r, Unit::Image, "0.04", "USD");
        let session = r.media.sessions.create_with("t", origin, None).await.unwrap().id;
        let out = call_in(&r, &session, json!({"prompt": "a"})).await;
        assert!(out.is_error && out.content.contains("an unattended call may only spend inside a media budget, and none is set for USD"), "{origin:?}: {}", out.content);
        assert_eq!(sent(&r), 0, "{origin:?}");
        // A budget in another currency is no budget for this one.
        budget(&r, json!({"budgets": {"EUR": {"day": "5"}}}));
        assert!(call_in(&r, &session, json!({"prompt": "a"})).await.is_error, "{origin:?}");
        budget(&r, json!({"budgets": {"USD": {"month": "0.05"}}}));
        assert!(!call_in(&r, &session, json!({"prompt": "a"})).await.is_error, "{origin:?}: inside the budget");
        let out = call_in(&r, &session, json!({"prompt": "b"})).await;
        assert!(out.is_error && out.content.contains("the monthly media budget of 0.05 USD would be passed"), "{origin:?}: {}", out.content);
        assert_eq!(sent(&r), 1, "{origin:?}");
    }
}

#[tokio::test]
async fn the_chat_and_voice_are_attended_but_a_task_turn_in_any_session_is_not() {
    let r = rig().await;
    price_flux(&r, Unit::Image, "0.04", "USD");
    let voice = r.media.sessions.create_with("t", SessionOrigin::Voice, None).await.unwrap().id;
    assert!(!call_in(&r, &voice, json!({"prompt": "a"})).await.is_error, "voice with no budget set runs: the owner is there");
    assert!(!call(&r, json!({"prompt": "b"})).await.is_error, "so does the chat");
    let session = r.session.clone();
    let out = CALL_SOURCE.scope(CallSource::Task, call_in(&r, &session, json!({"prompt": "c"}))).await;
    assert!(out.is_error && out.content.contains("an unattended call"), "a turn of a task is unattended whatever its session says: {}", out.content);
    // Free work is never refused: a local model with no price, unattended, with no budget.
    let r = rig().await;
    let task = r.media.sessions.create_with("t", SessionOrigin::Task, None).await.unwrap().id;
    assert!(!call_in(&r, &task, json!({"prompt": "free"})).await.is_error);
}

#[tokio::test]
async fn an_unattended_call_with_no_known_price_is_refused_and_an_attended_one_without_a_budget_is_counted_as_unpriced() {
    let r = rig().await;
    let task = r.media.sessions.create_with("t", SessionOrigin::Task, None).await.unwrap().id;
    let unknown = Estimate::Unknown { why: "no price is set for it".into() };
    let refusal = r.media.authorize("create_image", &unknown, &task, "custom", "flux", "flux (Pictures)").await.err().unwrap();
    assert!(refusal.what.contains("so an unattended call cannot be allowed"), "{refusal:?}");
    let ticket = r.media.authorize("create_image", &unknown, &r.session, "custom", "flux", "flux (Pictures)").await.expect("attended, no budget: it runs");
    assert_eq!(ticket.settle(None), None, "nothing to say about a price nobody knows");
    assert_eq!(r.media.budget_view()["unpriced"], json!({"today": 1, "month": 1}));
}

fn speech_on(r: &Rig, prices: Value) {
    r.media.settings.write().unwrap().patch(json!({"voice": {"sttProvider": "local", "sttUrl": r.fake.base, "ttsProvider": "local", "ttsUrl": r.fake.base, "ttsVoice": "alloy"}, "media": prices})).unwrap();
}

#[tokio::test]
async fn speech_and_hearing_are_estimated_by_the_owners_price_and_kept_to_the_budget() {
    use super::audio::{CreateAudio, Transcribe};
    let r = rig().await;
    speech_on(&r, json!({"speechPrices": {"tts:local": {"unit": "kchars", "amount": "0.015", "currency": "USD"}, "stt:local": {"unit": "second", "amount": "0.006", "currency": "USD"}},
                         "budgets": {"USD": {"day": "0.002"}}}));
    let say = CreateAudio::new(r.cell.clone());
    let text = "x".repeat(100);
    let a = say.assess(&json!({"text": text}));
    assert!(a.summary.contains("estimated 0.0015 USD") && !a.needs_approval, "{}", a.summary);
    let preview = say.preview(&json!({"text": text}), &ctx_in(&r.session)).await.unwrap();
    assert!(preview.contains("Estimate: estimated 0.0015 USD.\nBudget left: 0.002 USD today"), "{preview}");
    let out = say.call(json!({"text": text}), ctx_in(&r.session)).await.unwrap();
    assert!(!out.is_error && out.content.contains("\nestimated 0.0015 USD.\n"), "{}", out.content);
    let out = say.call(json!({"text": text}), ctx_in(&r.session)).await.unwrap();
    assert!(out.is_error && out.content.contains("the daily media budget of 0.002 USD would be passed"), "{}", out.content);
    assert_eq!(r.fake.requests().iter().filter(|s| s.path.ends_with("/audio/speech")).count(), 1, "the refused text was never sent");
    // Hearing: a price per second needs the length of the file; a WAV of 2 s is 0.012 USD, more than what is left.
    let wav = kagent_providers::voice::wav::from_pcm16(&vec![0u8; 96_000], 24_000);
    let a = r.media.sessions.put_artifact(&r.session, wav, kagent_core::session::artifacts::MadeBy::upload(), None, None).await.unwrap();
    let hear = Transcribe::new(r.cell.clone());
    let input = json!({"audio": a.id});
    assert!(hear.assess(&input).summary.contains("priced per second of audio (the estimate is on the card)"));
    assert!(hear.preview(&input, &ctx_in(&r.session)).await.unwrap().contains("Estimate: estimated 0.012 USD."));
    let out = hear.call(input.clone(), ctx_in(&r.session)).await.unwrap();
    assert!(out.is_error && out.content.contains("the daily media budget") && out.content.contains("estimated at 0.012 USD"), "{}", out.content);
    assert!(r.fake.requests().iter().all(|s| !s.path.ends_with("/audio/transcriptions")));
    r.media.settings.write().unwrap().patch(json!({"media": {"budgets": {"USD": {"day": "1"}}}})).unwrap();
    let out = hear.call(input, ctx_in(&r.session)).await.unwrap();
    assert!(!out.is_error && out.content.contains("\nestimated 0.012 USD.\n") && out.content.contains("open the browser"), "{}", out.content);
}
