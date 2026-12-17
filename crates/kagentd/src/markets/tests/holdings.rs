//! Holdings the owner types in (markets.md section 14), in a running rig with invented amounts: parsing, sums, rounding, stale prices, totals and who writes.

use serde_json::{json, Value};

use super::owner_rules::{quote, seed};
use super::*;
use crate::markets::holdings::LotInput;

fn lot(ticker: &str, qty: &str, price: &str) -> LotInput {
    serde_json::from_value(json!({"ticker": ticker, "quantity": qty, "price": price})).unwrap()
}

async fn rigged() -> Rig {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"enabled": true}}));
    seed(&r, &[100.0; 30], 120.0);
    r
}

fn pos(r: &Rig) -> Value {
    r.markets.holdings_json()["positions"][0].clone()
}

#[tokio::test]
async fn lots_are_parsed_strictly_and_each_refusal_names_its_field() {
    let r = rigged().await;
    let bad = |i: LotInput, want: &str| {
        let e = r.markets.add_lot(i).unwrap_err();
        assert!(e.contains(want), "{e}");
        assert!(!e.chars().any(|c| c.is_ascii_digit()) || e.contains("8 decimals") || e.contains("1000000000") || e.contains("120") || e.contains("2026-11-30"), "a refusal does not repeat the number typed: {e}");
    };
    bad(lot("ETH", "1", "1"), "ETH is not on the watchlist");
    for q in ["0", "-1", "1e-7", "NaN", "Infinity", "", "1,5", "0.123456789", "abc"] {
        bad(lot("BTC", q, "10"), "quantity is a number above 0 with at most 8 decimals");
    }
    bad(lot("BTC", "1", "0"), "price is a number above 0");
    bad(lot("BTC", "1000000001", "1"), "quantity is at most 1000000000");
    let mut d = lot("BTC", "1", "1");
    d.date = Some("2026-11-28".into());
    bad(d, "date is a day like 2026-11-30, not in the future");
    let mut d = lot("BTC", "1", "1");
    d.date = Some("26-1-1".into());
    bad(d, "date is a day");
    let mut n = lot("BTC", "1", "1");
    n.note = Some("x".repeat(121));
    bad(n, "the note is at most 120 characters");
    let mut n = lot("BTC", "1", "1");
    n.note = Some("a\nb".into());
    bad(n, "without control characters");
    assert!(r.markets.store.lots().is_empty(), "nothing was saved");
    // A JSON number is read through its digits; a coin quantity keeps all eight decimals.
    let i: LotInput = serde_json::from_value(json!({"ticker": "btc", "quantity": 0.00012345, "price": "59000.5", "date": "2026-11-27", "note": " bought on a dip "})).unwrap();
    let v = r.markets.add_lot(i).unwrap();
    assert_eq!((v["quantity"].as_str(), v["lots"][0]["note"].as_str(), v["lots"][0]["date"].as_str()), (Some("0.00012345"), Some("bought on a dip"), Some("2026-11-27")));
    let exp: LotInput = serde_json::from_value(json!({"ticker": "BTC", "quantity": 1e-7, "price": "1"})).unwrap();
    assert!(r.markets.add_lot(exp).unwrap_err().contains("quantity is a number"), "exponent form is refused");
    assert!(serde_json::from_value::<LotInput>(json!({"ticker": "BTC", "quantity": "1", "price": "1", "enabled": true})).is_err(), "no stray field");
}

#[tokio::test]
async fn the_average_is_computed_from_lots_and_money_is_rounded_once_from_exact_sums() {
    let r = rigged().await;
    r.markets.add_lot(lot("BTC", "2", "100.10")).unwrap();
    r.markets.add_lot(lot("BTC", "1", "130.20")).unwrap();
    let p = pos(&r);
    assert_eq!((p["quantity"].as_str(), p["cost"].as_str(), p["avgPrice"].as_str()), (Some("3.00"), Some("330.40"), Some("110.13333333")));
    // Price 120: value 360.00, gain 29.60 (8.96 %, shown 9.0).
    assert_eq!((p["value"].as_str(), p["gain"].as_str(), p["gainPct"].as_f64()), (Some("360.00"), Some("29.60"), Some(9.0)));
    assert_eq!(p["currency"], "USD");
    assert_eq!(p["lots"].as_array().unwrap().len(), 2);
    // Half a cent rounds away from zero, in the cost and in the loss.
    let r2 = rigged().await;
    r2.markets.add_lot(lot("BTC", "0.5", "0.01")).unwrap();
    assert_eq!(pos(&r2)["cost"], "0.01");
    let r3 = rigged().await;
    r3.markets.add_lot(lot("BTC", "1", "120.005")).unwrap();
    assert_eq!((pos(&r3)["gain"].as_str(), pos(&r3)["value"].as_str()), (Some("-0.01"), Some("120.00")));
    // Two positions' cents are not summed rounded: 0.4 + 0.4 of a cent in one total is 0.01, not 0.00.
    let x = 40_000_000_000_000i128; // 0.4 of a cent
    assert_eq!((crate::markets::amount::money16(x), crate::markets::amount::money16(2 * x)), ("0.00".to_string(), "0.01".to_string()));
}

#[tokio::test]
async fn edit_delete_and_the_stop_are_the_owners_and_a_last_lot_takes_its_stop_with_it() {
    let r = rigged().await;
    assert!(r.markets.set_stop("BTC", &json!("90")).unwrap_err().contains("set a stop on a position you hold"));
    let v = r.markets.add_lot(lot("BTC", "1", "100")).unwrap();
    let id = v["lots"][0]["id"].as_i64().unwrap();
    assert_eq!(r.markets.set_stop("btc", &json!("90.5")).unwrap()["stop"], "90.50");
    assert!(r.markets.set_stop("BTC", &json!("0")).unwrap_err().contains("stop is a number above 0"));
    assert!(r.markets.set_stop("BTC", &json!(-3)).unwrap_err().contains("stop is a number above 0"));
    let mut edit = lot("", "2", "110");
    edit.note = Some("changed".into());
    let v = r.markets.update_lot(id, edit).unwrap();
    assert_eq!((v["quantity"].as_str(), v["avgPrice"].as_str()), (Some("2.00"), Some("110.00")));
    assert!(r.markets.update_lot(id, lot("ETH", "1", "1")).unwrap_err().contains("a lot keeps its asset"));
    assert!(r.markets.update_lot(99, lot("", "1", "1")).unwrap_err().contains("no lot 99"));
    assert_eq!(r.markets.set_stop("BTC", &Value::Null).unwrap()["stop"], Value::Null);
    r.markets.set_stop("BTC", &json!("95")).unwrap();
    r.markets.delete_lot(id).unwrap();
    assert!(r.markets.store.stop("BTC").is_none() && r.markets.holdings_json()["positions"].as_array().unwrap().is_empty(), "no lot, no stop");
    assert!(r.markets.delete_lot(id).unwrap_err().contains("no lot"));
    r.markets.add_lot(lot("BTC", "1", "1")).unwrap();
    r.markets.add_lot(lot("BTC", "1", "2")).unwrap();
    r.markets.delete_position("btc").unwrap();
    assert!(r.markets.store.lots().is_empty());
    assert!(r.markets.delete_position("BTC").unwrap_err().contains("you hold no BTC"));
}

#[tokio::test]
async fn limits_on_lots_hold() {
    let r = rigged().await;
    for _ in 0..50 {
        r.markets.add_lot(lot("BTC", "1", "1")).unwrap();
    }
    assert!(r.markets.add_lot(lot("BTC", "1", "1")).unwrap_err().contains("at most 50 lots for one asset"));
}

#[tokio::test]
async fn a_price_that_is_not_current_is_never_shown_as_now_and_stays_out_of_the_totals() {
    let r = rigged().await;
    r.markets.add_lot(lot("BTC", "2", "100")).unwrap();
    let p = pos(&r);
    assert_eq!((p["current"].as_bool(), p["value"].as_str(), p["gain"].as_str()), (Some(true), Some("240.00"), Some("40.00")));
    let t = &r.markets.holdings_json()["totals"][0];
    assert_eq!((t["currency"].as_str(), t["counted"].as_u64(), t["notCounted"].as_u64(), t["value"].as_str(), t["cost"].as_str(), t["gain"].as_str(), t["gainPct"].as_f64()), (Some("USD"), Some(1), Some(0), Some("240.00"), Some("200.00"), Some("40.00"), Some(20.0)));
    // 3 days later the live quote is old: the numbers carry their age and the total leaves them out.
    r.advance(3 * 86_400);
    let p = pos(&r);
    assert_eq!((p["current"].as_bool(), p["ageSecs"].as_i64(), p["value"].as_str(), p["dayChange"].clone()), (Some(false), Some(3 * 86_400), Some("240.00"), Value::Null));
    let t = &r.markets.holdings_json()["totals"][0];
    assert_eq!((t["counted"].as_u64(), t["notCounted"].as_u64(), t["value"].as_str(), t["cost"].as_str()), (Some(0), Some(1), Some("0.00"), Some("0.00")));
    // No quote at all: no value, no gain.
    let none = rig(&[]).await;
    none.set(json!({"markets": {"enabled": true}}));
    crate::markets::watchlist::save(none.dir.path(), crate::markets::watchlist::Watchlist { assets: vec![crate::markets::types::Asset { ticker: "BTC".into(), name: String::new(), aliases: vec![], class: crate::markets::types::AssetClass::Crypto }], ..Default::default() }).unwrap();
    none.markets.add_lot(lot("BTC", "2", "100")).unwrap();
    let p = pos(&none);
    assert_eq!((p["price"].clone(), p["value"].clone(), p["gain"].clone(), p["cost"].as_str(), p["current"].as_bool()), (Value::Null, Value::Null, Value::Null, Some("200.00"), Some(false)));
}

#[tokio::test]
async fn the_day_change_is_the_rows_own_and_a_delayed_quote_is_current_for_four_days() {
    let r = rigged().await;
    r.markets.store.save_quote(&crate::markets::prices::Quote { ticker: "BTC".into(), price: 120.0, ts: T0, source: "Kraken".into(), delayed: false, prev_close: Some(100.0), open: None, note: String::new() }).unwrap();
    r.markets.add_lot(lot("BTC", "2", "100")).unwrap();
    let p = pos(&r);
    assert_eq!((p["dayChange"].as_str(), p["dayChangePct"].as_f64()), (Some("40.00"), Some(20.0)), "{p}");
    r.markets.store.save_quote(&crate::markets::prices::Quote { ticker: "BTC".into(), price: 120.0, ts: T0 + 1, source: "Alpha Vantage".into(), delayed: true, prev_close: Some(100.0), open: None, note: String::new() }).unwrap();
    r.advance(2 * 86_400);
    let p = pos(&r);
    assert_eq!((p["current"].as_bool(), p["delayed"].as_bool()), (Some(true), Some(true)));
    r.advance(3 * 86_400);
    assert_eq!(pos(&r)["current"], false);
    quote(&r, 130.0);
}

#[tokio::test]
async fn totals_are_one_per_quote_currency_and_a_removed_asset_keeps_its_position_without_a_price() {
    let r = rigged().await;
    r.markets.add_lot(lot("BTC", "1", "100")).unwrap();
    assert_eq!(r.markets.holdings_json()["totals"].as_array().unwrap().len(), 1);
    crate::markets::watchlist::save(r.dir.path(), crate::markets::watchlist::Watchlist::default()).unwrap();
    let p = pos(&r);
    assert_eq!((p["onWatchlist"].as_bool(), p["price"].clone(), p["quantity"].as_str()), (Some(false), Value::Null, Some("1.00")));
    r.markets.store.prune(T0 + 1_000 * 86_400).unwrap();
    assert_eq!(r.markets.store.lots().len(), 1, "pruning never touches holdings");
}

#[test]
fn the_store_file_and_its_wal_are_the_owners_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("markets.sqlite");
    let s = Store::open(&path).unwrap();
    s.add_lot(&crate::markets::store_holdings::Lot { id: 0, ticker: "BTC".into(), qty: 1, price: 1, date: String::new(), note: String::new() }).unwrap();
    for f in ["markets.sqlite", "markets.sqlite-wal", "markets.sqlite-shm"] {
        let p = dir.path().join(f);
        if p.exists() {
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600, "{f}");
        }
    }
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
}
