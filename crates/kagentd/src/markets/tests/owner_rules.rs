//! The owner's rules (markets.md section 13) in a running rig: the file, the switch, the gate, the alert, and who may write.

use std::sync::Arc;

use serde_json::json;

use super::alerts::FakeEnv;
use super::*;
use crate::markets::guard::forbidden;
use crate::markets::prices::{day_of, Candle, Quote};
use crate::markets::rules_http::RuleInput;
use crate::markets::types::{Asset, AssetClass, Urgency};

pub const DAY: i64 = 86_400;

pub fn seed(r: &Rig, closes: &[f64], live: f64) {
    crate::markets::watchlist::save(r.dir.path(), crate::markets::watchlist::Watchlist { assets: vec![Asset { ticker: "BTC".into(), name: "Bitcoin".into(), aliases: vec![], class: AssetClass::Crypto }], ..Default::default() }).unwrap();
    // The last close is the day before `T0`.
    let n = closes.len() as i64;
    let candles: Vec<Candle> = closes.iter().enumerate().map(|(i, c)| Candle { day: day_of(T0 - (n - i as i64) * DAY), open: *c, high: *c, low: *c, close: *c, volume: 100.0 }).collect();
    r.markets.store.save_candles("BTC", &candles).unwrap();
    quote(r, live);
}

pub fn quote(r: &Rig, price: f64) {
    let ts = r.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    r.markets.store.save_quote(&Quote { ticker: "BTC".into(), price, ts, source: "Kraken".into(), delayed: false, prev_close: None, open: None, note: String::new() }).unwrap();
}

pub fn input(text: &str) -> RuleInput {
    let r = crate::markets::rules::Rule::parse_text(text).unwrap();
    serde_json::from_value(json!({"name": "BTC dip", "ticker": r.ticker, "condition": r.condition, "value": r.value, "days": r.days, "cooldownHours": r.cooldown_hours})).unwrap()
}

async fn rigged() -> Rig {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"enabled": true}}));
    seed(&r, &[100.0; 30], 100.0);
    r
}

fn tick(r: &Rig, price: f64) -> Vec<String> {
    quote(r, price);
    r.markets.evaluate_rules(&["BTC".to_string()])
}

#[tokio::test]
async fn a_rule_is_created_off_and_only_an_edit_or_the_switch_changes_that() {
    let r = rigged().await;
    let v = r.markets.create_rule(input("BTC drawdown 20% 10d")).unwrap();
    assert_eq!((v["id"].as_str(), v["enabled"].as_bool()), (Some("r1"), Some(false)));
    assert!(v["notes"][0].as_str().unwrap().contains("backtest it, then switch it on"));
    assert!(tick(&r, 50.0).is_empty(), "off: a crash raises nothing");
    assert!(r.markets.store.events_since(0, 10).is_empty());
    // `enabled: true` in the body is ignored, and said so.
    let mut with = input("BTC drawdown 30% 10d");
    with.enabled = Some(true);
    let v = r.markets.create_rule(with).unwrap();
    assert_eq!(v["enabled"], false);
    assert!(v["notes"][0].as_str().unwrap().contains("created off"));
    assert!(r.markets.set_rule_enabled("r1", true).unwrap()["enabled"].as_bool().unwrap());
    // An edit switches it off again, and its state starts over.
    let v = r.markets.update_rule("r1", input("BTC drawdown 25% 10d")).unwrap();
    assert_eq!((v["enabled"].as_bool(), v["value"].as_f64()), (Some(false), Some(25.0)));
    assert!(r.markets.update_rule("r9", input("BTC drawdown 25% 10d")).unwrap_err().contains("no rule r9"));
    assert!(r.markets.update_rule("r1", input("ETH drawdown 25% 10d")).unwrap_err().contains("ETH is not on the watchlist"));
    r.markets.delete_rule("r2").unwrap();
    assert_eq!(r.markets.rules().len(), 1);
    assert!(r.markets.delete_rule("r2").unwrap_err().contains("no rule r2"));
}

#[tokio::test]
async fn an_enabled_rule_fires_on_the_crash_once_and_the_alert_goes_the_existing_way() {
    let r = rigged().await;
    let env = Arc::new(FakeEnv { chat: true, ..Default::default() });
    r.markets.set_env(env.clone());
    r.markets.create_rule(input("BTC drawdown 20% 10d")).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    assert!(tick(&r, 90.0).is_empty(), "10 % is not 20 %");
    let ids = tick(&r, 75.0);
    assert_eq!(ids.len(), 1);
    let e = r.markets.store.event(&ids[0]).unwrap();
    assert_eq!((e.kind.as_str(), e.urgency, e.rule.as_str()), ("rule", Urgency::Now, "owner-rule"));
    assert!(e.numbers[0].contains("25.0 % below its highest close of the last 10 days"), "{:?}", e.numbers);
    assert!(tick(&r, 70.0).is_empty(), "still under the line: one alert, not one per pass");
    r.advance(300);
    r.markets.announce().await;
    let kinds = env.kinds();
    assert_eq!(kinds, [format!("telegram-card:{}", ids[0]), "desktop:Market alert".to_string()]);
    let text = env.sent.lock().unwrap()[0].1.clone();
    assert!(text.contains("BTC: BTC dip") && text.contains("your rule fired") && text.ends_with("Not advice."), "{text}");
    assert!(text.contains("Based on: your rule \u{201c}BTC dip\u{201d}"), "{text}");
    assert!(forbidden(&text).is_empty(), "{text}");
    let st = r.markets.rule_state("r1");
    assert_eq!((st.fired, st.last_fired > 0), (1, true));
}

#[tokio::test]
async fn switching_on_a_rule_that_is_already_true_does_not_fire_it_and_it_rearms_when_false() {
    let r = rigged().await;
    quote(&r, 70.0);
    r.markets.create_rule(input("BTC drawdown 20% 10d")).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    assert!(!r.markets.rule_state("r1").armed);
    assert!(tick(&r, 70.0).is_empty(), "true when switched on: waits");
    // The window still holds 100s; a recovery inside the window is not a "false" until the price is within the line.
    assert!(tick(&r, 95.0).is_empty());
    assert!(r.markets.rule_state("r1").armed);
    assert_eq!(tick(&r, 60.0).len(), 1);
}

#[tokio::test]
async fn nothing_is_evaluated_while_off_for_other_assets_or_with_a_stale_quote() {
    let r = rigged().await;
    r.markets.create_rule(input("BTC price_below 90")).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    quote(&r, 80.0);
    assert!(r.markets.evaluate_rules(&["ETH".to_string()]).is_empty(), "only the assets that got a quote");
    r.set(json!({"markets": {"enabled": false}}));
    assert!(r.markets.evaluate_rules(&["BTC".to_string()]).is_empty(), "the feature is off");
    r.set(json!({"markets": {"enabled": true}}));
    r.advance(3600);
    assert!(r.markets.evaluate_rules(&["BTC".to_string()]).is_empty(), "a quote an hour old is not a price now");
    assert!(r.markets.rule_state("r1").note.contains("not evaluated: the last quote is 60 minutes old"), "{}", r.markets.rule_state("r1").note);
    quote(&r, 80.0);
    assert_eq!(r.markets.evaluate_rules(&["BTC".to_string()]).len(), 1);
}

#[tokio::test]
async fn the_cooldown_and_the_hourly_cap_of_the_existing_path_hold() {
    let r = rigged().await;
    let env = Arc::new(FakeEnv { chat: true, ..Default::default() });
    r.markets.set_env(env.clone());
    r.set(json!({"markets": {"channels": {"now": {"telegram": true, "desktop": false}}, "maxNowPerHour": 1}}));
    r.markets.create_rule(input("BTC price_below 90 cooldown 1h")).unwrap();
    r.markets.create_rule(input("BTC price_below 80 cooldown 1h")).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    r.markets.set_rule_enabled("r2", true).unwrap();
    assert_eq!(tick(&r, 70.0).len(), 2);
    r.markets.announce().await;
    assert_eq!(env.kinds().len(), 1, "the cap of one an hour: the second folds");
    tick(&r, 95.0);
    r.advance(1800);
    assert!(tick(&r, 70.0).is_empty(), "armed again but inside the cooldown of an hour");
    r.advance(1900);
    assert_eq!(tick(&r, 70.0).len(), 2, "cooldown over, condition true again");
}
