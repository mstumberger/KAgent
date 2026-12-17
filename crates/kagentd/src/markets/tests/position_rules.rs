//! Rules on the owner's position (markets.md section 14.5 and 14.6): the three conditions at their edges, the gate, the alert's words, the backtest note.

use serde_json::json;

use super::owner_rules::{input, quote, seed};
use super::*;
use crate::markets::guard::forbidden;
use crate::markets::holdings::{LotInput, Pos};
use crate::markets::measure::{measure_with, Pt};
use crate::markets::rules::Rule;

fn rule(text: &str) -> Rule {
    let mut r = Rule::parse_text(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    r.name = "n".into();
    r
}

fn at(price: f64) -> Vec<Pt> {
    vec![Pt { day: 700_000, close: price, volume: None }]
}

/// Two units bought at 100 each: cost 200.
fn pos(stop: Option<f64>) -> Pos {
    Pos { ticker: "BTC".into(), currency: "USD", qty: 200_000_000, cost: 200 * 10i128.pow(16), stop: stop.map(|s| (s * 1e8) as i64) }
}

fn fires(text: &str, price: f64, p: &Pos) -> bool {
    measure_with(&at(price), &rule(text), Some(p)).unwrap().fired
}

#[test]
fn the_text_forms_the_words_and_the_validation_sentences() {
    let tickers = vec!["BTC".to_string()];
    for text in ["BTC position_gain_pct 50%", "BTC position_gain_pct -20%", "BTC position_gain_money -500", "BTC position_gain_money 1,200.5", "BTC stop_distance 3%", "BTC stop_distance 0%"] {
        let r = rule(text);
        r.check(&tickers).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(Rule::parse_text(&r.text()).unwrap().text(), r.text(), "{text}");
    }
    assert_eq!(rule("BTC position_gain_pct 50%").words(), "your BTC position is at least 50 % above its cost");
    assert_eq!(rule("BTC position_gain_pct -20%").words(), "your BTC position is at least 20 % below its cost");
    assert_eq!(rule("BTC position_gain_money -500").words(), "your BTC position is at least 500.00 below its cost");
    assert_eq!(rule("BTC stop_distance 3%").words(), "BTC is at or within 3 % above your stop");
    assert_eq!(rule("BTC stop_distance 0").words(), "BTC is at or under your stop");
    for (text, want) in [
        ("BTC position_gain_pct 0.1%", "value for position_gain_pct is 0.5 to 1000 (a gain) or -95 to -0.5 (a loss), in percent"),
        ("BTC position_gain_pct -96%", "or -95 to -0.5 (a loss)"),
        ("BTC position_gain_pct 0", "value for position_gain_pct is"),
        ("BTC position_gain_money 0.001", "value for position_gain_money is 0.01 to 1e12 (a gain) or -1e12 to -0.01 (a loss)"),
        ("BTC stop_distance 51%", "value for stop_distance is 0 to 50 (percent)"),
        ("BTC stop_distance 3% 10d", "stop_distance has no window: leave days out"),
    ] {
        let e = Rule::parse_text(text).and_then(|mut r| {
            r.name = "n".into();
            r.check(&tickers).map(|_| r)
        });
        assert!(e.as_ref().is_err_and(|e| e.contains(want)), "{text}: {e:?}");
    }
}

#[test]
fn a_gain_a_loss_and_a_stop_fire_at_their_edges_and_not_a_hair_before() {
    let p = pos(Some(90.0));
    // Gain 50 % is 300 for two units at 100.
    assert!(fires("BTC position_gain_pct 50%", 150.0, &p) && !fires("BTC position_gain_pct 50%", 149.99, &p));
    assert!(fires("BTC position_gain_pct -20%", 80.0, &p) && !fires("BTC position_gain_pct -20%", 80.01, &p));
    assert!(fires("BTC position_gain_money 100", 150.0, &p) && !fires("BTC position_gain_money 100", 149.99, &p));
    assert!(fires("BTC position_gain_money -100", 50.0, &p) && !fires("BTC position_gain_money -100", 50.01, &p));
    // The stop is 90: 3 % above it is 92.70.
    assert!(fires("BTC stop_distance 3%", 92.7, &p) && !fires("BTC stop_distance 3%", 92.71, &p));
    assert!(fires("BTC stop_distance 0%", 90.0, &p) && fires("BTC stop_distance 0%", 80.0, &p) && !fires("BTC stop_distance 0%", 90.01, &p));
    let low = measure_with(&at(88.0), &rule("BTC stop_distance 3%"), Some(&p)).unwrap();
    assert_eq!(low.text, "BTC 88.00 is 2.2 % under your stop 90.00");
    let up = measure_with(&at(120.0), &rule("BTC position_gain_pct 10%"), Some(&p)).unwrap();
    assert_eq!(up.text, "BTC: your position is 20.0 % above its cost");
    let money = measure_with(&at(120.0), &rule("BTC position_gain_money 10"), Some(&p)).unwrap();
    assert_eq!(money.text, "BTC: your position is 40.00 USD above its cost");
    // Without a position or without a stop there is no reading, with the reason.
    assert!(measure_with(&at(1.0), &rule("BTC position_gain_pct 5%"), None).unwrap_err().contains("you hold no BTC"));
    assert!(measure_with(&at(1.0), &rule("BTC stop_distance 5%"), Some(&pos(None))).unwrap_err().contains("you set no stop for BTC"));
}

async fn rigged() -> Rig {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"enabled": true}}));
    seed(&r, &[100.0; 30], 100.0);
    r
}

fn lot(qty: &str, price: &str) -> LotInput {
    serde_json::from_value(json!({"ticker": "BTC", "quantity": qty, "price": price})).unwrap()
}

fn tick(r: &Rig, price: f64) -> Vec<String> {
    quote(r, price);
    r.markets.evaluate_rules(&["BTC".to_string()])
}

#[tokio::test]
async fn a_rule_on_the_position_fires_once_through_the_existing_gate_and_its_alert_carries_no_amount() {
    let r = rigged().await;
    r.markets.add_lot(lot("2.5", "100")).unwrap();
    r.markets.set_stop("BTC", &json!("90")).unwrap();
    r.markets.create_rule(input("BTC position_gain_pct 50%")).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    assert!(tick(&r, 140.0).is_empty());
    let ids = tick(&r, 150.0);
    assert_eq!(ids.len(), 1);
    assert!(tick(&r, 160.0).is_empty(), "disarmed until the condition is false again");
    let e = r.markets.store.event(&ids[0]).unwrap();
    assert_eq!((e.urgency, e.rule.as_str()), (crate::markets::types::Urgency::Now, "owner-rule"));
    let alert = crate::markets::texts::alert(&e);
    let everything = format!("{alert} {:?} {} {}", e.numbers, e.why, crate::markets::texts::details(&e));
    assert!(everything.contains("BTC: your position is 50.0 % above its cost") && everything.contains("As if you held today's position over that history."), "{everything}");
    // The quantity (2.5), the cost (250), the value (375) and the stop (90) of the position are not in it.
    for secret in ["2.5", "250.00", "250", "375", "93.75", "90.00"] {
        assert!(!everything.contains(secret), "{secret} is in {everything}");
    }
    assert!(forbidden(&alert).is_empty(), "{alert}");
}

#[tokio::test]
async fn the_money_rule_says_the_gain_and_only_the_gain_and_a_stop_rule_the_distance() {
    let r = rigged().await;
    r.markets.add_lot(lot("2", "100")).unwrap();
    r.markets.set_stop("BTC", &json!("90")).unwrap();
    r.markets.create_rule(input("BTC position_gain_money -100")).unwrap();
    r.markets.create_rule(input("BTC stop_distance 3%")).unwrap();
    for id in ["r1", "r2"] {
        r.markets.set_rule_enabled(id, true).unwrap();
    }
    assert!(tick(&r, 95.0).is_empty());
    let ids = tick(&r, 50.0);
    assert_eq!(ids.len(), 2, "both lines were crossed");
    let texts: Vec<String> = ids.iter().map(|i| crate::markets::texts::alert(&r.markets.store.event(i).unwrap())).collect();
    let all = texts.join("\n");
    assert!(all.contains("BTC: your position is 100.00 USD below its cost") && all.contains("BTC 50.00 is 44.4 % under your stop 90.00"), "{all}");
    assert!(!all.contains("200.00") && !all.contains("Value") && !all.contains("quantity"), "{all}");
}

#[tokio::test]
async fn a_rule_whose_position_is_gone_does_not_fire_and_says_why() {
    let r = rigged().await;
    let v = r.markets.add_lot(lot("2", "100")).unwrap();
    r.markets.create_rule(input("BTC position_gain_pct 10%")).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    r.markets.delete_lot(v["lots"][0]["id"].as_i64().unwrap()).unwrap();
    assert!(tick(&r, 500.0).is_empty(), "no position, no alert");
    let j = r.markets.rules_json();
    assert_eq!(j["rules"][0]["now"]["why"], "you hold no BTC, so a rule on your position has nothing to read");
    assert!(j["rules"][0]["state"]["note"].as_str().unwrap().starts_with("not evaluated: you hold no BTC"));
    assert!(r.markets.backtest_json(&json!({"ruleId": "r1"})).unwrap_err().contains("you hold no BTC: a backtest of a rule on your position needs one"));
    // A rule without a stop says that.
    r.markets.add_lot(lot("1", "1")).unwrap();
    r.markets.create_rule(input("BTC stop_distance 3%")).unwrap();
    assert_eq!(r.markets.rules_json()["rules"][1]["now"]["why"], "you set no stop for BTC");
}

#[tokio::test]
async fn the_backtest_uses_todays_position_over_past_prices_and_says_so() {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"enabled": true}}));
    seed(&r, &[100.0, 100.0, 120.0, 160.0, 90.0, 100.0], 100.0);
    r.markets.add_lot(lot("1", "100")).unwrap();
    let b = r.markets.backtest_json(&json!({"text": "BTC position_gain_pct 50%"})).unwrap();
    assert_eq!(b["fires"], 1, "only the 160 close is 60 % over today's cost");
    let notes = b["notes"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(notes.iter().any(|n| n.starts_with("as if you had held today's position") && n.ends_with("what you held then is not known")), "{notes:?}");
    assert!(b["text"].as_str().unwrap().contains("as if you had held today's position"), "{}", b["text"]);
    assert!(!b.to_string().contains("100.00") || !notes.join(" ").contains("100"), "the note has no amount");
    // A rule on the price alone has no such note.
    let plain = r.markets.backtest_json(&json!({"text": "BTC price_above 150"})).unwrap();
    assert!(!plain["notes"].to_string().contains("as if you had held"));
}

#[tokio::test]
async fn the_tool_shows_the_percent_of_a_position_rule_and_never_its_money() {
    use crate::markets::tool::describe;
    let r = rigged().await;
    r.markets.add_lot(lot("2", "100")).unwrap();
    r.markets.create_rule(input("BTC position_gain_pct 10%")).unwrap();
    r.markets.create_rule(input("BTC position_gain_money 10")).unwrap();
    quote(&r, 130.0);
    let text = describe(&r.markets, &json!({"action": "rules"})).unwrap();
    assert!(text.contains("BTC: your position is 30.0 % above its cost") && text.contains("the gain in money is given by the holdings action only"), "{text}");
    assert!(!text.contains("60.00"), "{text}");
}
