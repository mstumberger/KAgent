//! The live voice meter (usage.md section 14) with the real counters. There is no live usage message in this repository's fixtures,
//! so the reports are fed to the meter directly: the amounts below are made up, not recorded.

use chrono::NaiveDate;
use kagent_providers::config::ModelEntry;
use kagent_providers::price::TokenPrice;

use super::live_meter::{Counting, LiveMeter};
use super::tests::{at, hub};
use super::UsageHub;

fn with_models(hub: &UsageHub) {
    let row = |id: &str, price: Option<TokenPrice>| {
        let mut m = ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec![], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() };
        m.capabilities.token_price = price;
        m
    };
    hub.providers
        .update("gemini", |p| {
            p.models.push(row("live-priced", Some(TokenPrice::new("1", "2", None, None, "USD").unwrap())));
            p.models.push(row("live-unpriced", None));
        })
        .unwrap();
}

fn today(hub: &UsageHub) -> chrono::DateTime<chrono::Local> {
    hub.now_local()
}

fn voice_row(hub: &UsageHub, model: &str) -> Option<crate::usage::store::DayRow> {
    let d = today(hub).format("%Y-%m-%d").to_string();
    hub.counters.days(&d, &d).into_iter().find(|r| r.model == model && r.source == "voice")
}

#[test]
fn a_cumulative_counter_is_counted_once_across_updates_and_a_reconnect() {
    let (_d, hub, _rx) = hub();
    with_models(&hub);
    let mut m = LiveMeter::new("gemini", "live-priced", "s1", Counting::Cumulative);
    m.connected();
    // Updates of one connection: 100 then 250 then 250 again (a repeat) are 250 in all.
    m.report(100, 10);
    m.report(250, 30);
    m.report(250, 30);
    m.end_connection(&hub);
    // The resumed connection starts its counters again: 40 is new use, 90 adds 50.
    m.report(40, 4);
    m.report(90, 9);
    m.finish_after(&hub, Some(30));
    let r = voice_row(&hub, "live-priced").unwrap();
    assert_eq!((r.input_tokens, r.output_tokens, r.requests), (340, 39, 2), "one row per connection, 250+90 in, 30+9 out");
    // 340 * 1 + 39 * 2 millionths of a dollar per token: priced from the model, estimated.
    assert_eq!((r.cost, r.currency.as_str(), r.estimated, r.unpriced), (Some(0.000418), "USD", 2, 0));
    assert!(hub.counters.live_not_reported("2000-01-01", "2999-12-31").is_empty(), "it reported");
}

#[test]
fn per_update_counters_are_added() {
    let (_d, hub, _rx) = hub();
    with_models(&hub);
    let mut m = LiveMeter::new("gemini", "live-priced", "s1", Counting::PerUpdate);
    m.connected();
    m.report(100, 10);
    m.report(50, 5);
    m.finish_after(&hub, Some(5));
    let r = voice_row(&hub, "live-priced").unwrap();
    assert_eq!((r.input_tokens, r.output_tokens, r.requests), (150, 15, 1));
}

#[test]
fn an_unpriced_live_model_is_unknown_never_zero() {
    let (_d, hub, _rx) = hub();
    with_models(&hub);
    let mut m = LiveMeter::new("gemini", "live-unpriced", "s1", Counting::Cumulative);
    m.connected();
    m.report(100, 10);
    m.finish_after(&hub, Some(5));
    let r = voice_row(&hub, "live-unpriced").unwrap();
    assert_eq!((r.input_tokens, r.cost, r.unpriced), (100, None, 1));
    assert_eq!(hub.counters.day_spent(today(&hub), "USD"), 0, "no cost is known, none is added");
}

#[test]
fn live_usage_adds_to_the_days_spend() {
    let (_d, hub, _rx) = hub();
    with_models(&hub);
    let mut m = LiveMeter::new("gemini", "live-priced", "s1", Counting::Cumulative);
    m.connected();
    m.report(1_000_000, 0);
    m.finish_after(&hub, Some(5));
    assert_eq!(hub.counters.day_spent(today(&hub), "USD"), 1_000_000, "1 USD of input, as the day's total");
}

#[test]
fn a_session_with_no_usage_is_not_reported_with_its_duration_and_a_reported_one_is_not_listed() {
    let (_d, hub, _rx) = hub();
    with_models(&hub);
    let mut quiet = LiveMeter::new("gemini", "live-priced", "quiet", Counting::Cumulative);
    quiet.connected();
    quiet.end_connection(&hub);
    quiet.finish_after(&hub, Some(95));
    let mut loud = LiveMeter::new("gemini", "live-priced", "loud", Counting::Cumulative);
    loud.connected();
    loud.report(1, 1);
    loud.finish_after(&hub, Some(10));
    let mut never = LiveMeter::new("gemini", "live-priced", "never", Counting::Cumulative);
    never.finish_after(&hub, None);
    let d = today(&hub).format("%Y-%m-%d").to_string();
    let listed = hub.counters.live_not_reported(&d, &d);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!((listed[0].session.as_str(), listed[0].seconds, listed[0].model.as_str()), ("quiet", 95, "live-priced"));
    assert!(voice_row(&hub, "live-priced").is_some_and(|r| r.requests == 1), "the quiet session counted nothing, 0 tokens is not a request");
    let day = NaiveDate::parse_from_str(&d, "%Y-%m-%d").unwrap();
    let report = hub.report(day, day);
    assert_eq!(report["liveNotReported"][0]["seconds"], 95);
    assert_eq!(report["liveNotReported"][0]["providerName"], "Google Gemini");
}

#[test]
fn a_resumed_session_adds_its_seconds_and_is_reported_once_any_part_reported() {
    let (_d, hub, _rx) = hub();
    let t = at(2026, 12, 12, 10, 0);
    hub.counters.live_session_ended(t, "s", "gemini", "m", 30, false);
    hub.counters.live_session_ended(t, "s", "gemini", "m", 20, false);
    assert_eq!(hub.counters.live_not_reported("2026-12-12", "2026-12-12")[0].seconds, 50);
    hub.counters.live_session_ended(t, "s", "gemini", "m", 5, true);
    assert!(hub.counters.live_not_reported("2026-12-12", "2026-12-12").is_empty());
    hub.counters.prune(at(2028, 12, 12, 10, 0));
    assert!(hub.counters.live_not_reported("2026-01-01", "2026-12-31").is_empty());
}
