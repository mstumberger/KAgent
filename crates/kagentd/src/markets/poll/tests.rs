use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::markets::prices::{Budget, Candle, Quote};
use crate::markets::tests::{rig, Rig, T0};
use crate::markets::types::AssetClass;

/// A source that answers what a test scripted, and counts its calls.
struct Script {
    class: AssetClass,
    budget: Budget,
    batch: bool,
    quotes: Mutex<Vec<Result<Vec<Quote>, SourceError>>>,
    calls: Mutex<(u32, u32)>,
    ready: bool,
}

impl Script {
    fn crypto(quotes: Vec<Result<Vec<Quote>, SourceError>>) -> Self {
        Self { class: AssetClass::Crypto, budget: Budget { per_min: 20, per_day: None }, batch: true, quotes: Mutex::new(quotes), calls: Mutex::new((0, 0)), ready: true }
    }
}

#[async_trait]
impl PriceSource for Script {
    fn name(&self) -> &'static str {
        "Script"
    }
    fn class(&self) -> AssetClass {
        self.class
    }
    fn budget(&self) -> Budget {
        self.budget
    }
    fn interval(&self) -> i64 {
        60
    }
    fn delayed(&self) -> bool {
        false
    }
    fn batch(&self) -> bool {
        self.batch
    }
    async fn ready(&self) -> bool {
        self.ready
    }
    async fn quotes(&self, _a: &[Asset], _now: i64) -> Result<Vec<Quote>, SourceError> {
        self.calls.lock().unwrap().0 += 1;
        let mut q = self.quotes.lock().unwrap();
        if q.is_empty() { Ok(Vec::new()) } else { q.remove(0) }
    }
    async fn daily(&self, _a: &Asset) -> Result<Vec<Candle>, SourceError> {
        self.calls.lock().unwrap().1 += 1;
        Ok(vec![Candle { day: day_of(T0), open: 1.0, high: 2.0, low: 0.5, close: 1.5, volume: 9.0 }])
    }
}

fn q(price: f64, ts: i64) -> Quote {
    Quote { ticker: "BTC".into(), price, ts, source: "Script".into(), delayed: false, prev_close: None, open: None, note: String::new() }
}

async fn with(src: Script) -> (Rig, std::sync::Arc<Script>) {
    let src = std::sync::Arc::new(src);
    let mut r = rig(&[]).await;
    let m = std::sync::Arc::get_mut(&mut r.markets).unwrap();
    m.sources = vec![src.clone()];
    r.set(serde_json::json!({"markets": {"enabled": true}}));
    crate::markets::watchlist::save(r.dir.path(), crate::markets::watchlist::Watchlist { assets: vec![Asset { ticker: "BTC".into(), name: "Bitcoin".into(), aliases: vec![], class: AssetClass::Crypto }], ..Default::default() }).unwrap();
    (r, src)
}

#[tokio::test]
async fn quotes_history_and_a_threshold_event() {
    let (r, src) = with(Script::crypto(vec![Ok(vec![q(100.0, T0)]), Ok(vec![q(91.0, T0 + 1800)])])).await;
    assert!(r.markets.poll_prices().await.is_empty());
    assert_eq!(r.markets.store.last_quote("BTC").unwrap().price, 100.0);
    assert_eq!(r.markets.store.candles("BTC", 5).len(), 1, "history is filled once");
    r.advance(1800);
    let raised = r.markets.poll_prices().await;
    assert_eq!(raised.len(), 1);
    let e = r.markets.store.event(&raised[0]).unwrap();
    assert_eq!((e.kind.as_str(), e.urgency, e.rule.as_str()), ("price", Urgency::Now, "price-threshold"));
    assert_eq!(e.title, "BTC fell 9.0 % in 1 h");
    assert!(e.numbers[0].contains("your threshold is 7.0 %"), "{:?}", e.numbers);
    assert_eq!(src.calls.lock().unwrap().1, 1);
}

#[tokio::test]
async fn nothing_is_asked_while_off_or_without_a_key_and_a_move_is_told_once_per_four_hours() {
    let (r, src) = with(Script::crypto(vec![Ok(vec![q(100.0, T0)]), Ok(vec![q(90.0, T0 + 120)]), Ok(vec![q(80.0, T0 + 240)])])).await;
    r.set(serde_json::json!({"markets": {"enabled": false}}));
    assert!(r.markets.poll_prices().await.is_empty());
    assert_eq!(*src.calls.lock().unwrap(), (0, 0), "off: nothing asked");
    r.set(serde_json::json!({"markets": {"enabled": true}}));
    r.markets.poll_prices().await;
    r.advance(120);
    assert_eq!(r.markets.poll_prices().await.len(), 1);
    r.advance(120);
    assert!(r.markets.poll_prices().await.is_empty(), "the same direction within four hours is not told again");
    let (r2, src2) = with(Script { ready: false, ..Script::crypto(vec![]) }).await;
    r2.markets.poll_prices().await;
    assert_eq!(*src2.calls.lock().unwrap(), (0, 0), "a source that is not ready (no key) is not asked");
}

#[tokio::test]
async fn the_budget_the_interval_and_the_backoff_hold() {
    let (r, src) = with(Script { budget: Budget { per_min: 1, per_day: None }, ..Script::crypto(vec![Err(SourceError::Limit("slow down".into())), Ok(vec![q(1.0, T0)])]) }).await;
    r.markets.poll_prices().await;
    assert_eq!(src.calls.lock().unwrap().0, 1);
    assert_eq!(r.markets.source_status("Script").failures, 1);
    assert_eq!(r.markets.source_status("Script").error, "slow down");
    r.advance(30);
    r.markets.poll_prices().await;
    assert_eq!(src.calls.lock().unwrap().0, 1, "the backoff of a minute holds");
    r.advance(61);
    r.markets.poll_prices().await;
    assert_eq!(src.calls.lock().unwrap().0, 2);
    assert_eq!(r.markets.source_status("Script").failures, 0, "a success clears the backoff");
    r.advance(30);
    r.markets.poll_prices().await;
    assert_eq!(src.calls.lock().unwrap().0, 2, "the interval of the source holds");
}

#[tokio::test]
async fn a_days_allowance_survives_a_restart() {
    let (r, src) = with(Script { budget: Budget { per_min: 5, per_day: Some(2) }, ..Script::crypto(vec![Ok(vec![q(1.0, T0)]), Ok(vec![q(1.0, T0 + 100)]), Ok(vec![q(1.0, T0 + 200)])]) }).await;
    r.markets.poll_prices().await;
    assert_eq!(*src.calls.lock().unwrap(), (1, 1), "a quote call and a history call: the day's two");
    r.markets.ledgers.lock().unwrap().clear();
    r.advance(100);
    r.markets.poll_prices().await;
    assert_eq!(src.calls.lock().unwrap().0, 1, "the count was read back from the store: none left today");
}

#[tokio::test]
async fn the_rows_of_the_watchlist_show_change_delay_and_a_sparkline() {
    let (r, _src) = with(Script::crypto(vec![])).await;
    let s = &r.markets.store;
    s.save_quote(&q(100.0, T0 - 24 * 3600)).unwrap();
    s.save_quote(&q(110.0, T0)).unwrap();
    s.save_candles("BTC", &(1..=40).map(|d| Candle { day: format!("2026-10-{d:02}"), open: 1.0, high: 2.0, low: 0.5, close: d as f64, volume: 1.0 }).collect::<Vec<_>>()).unwrap();
    let rows = r.markets.rows();
    assert_eq!(rows.len(), 1);
    assert!((rows[0].change_pct.unwrap() - 10.0).abs() < 1e-9, "against the quote of a day ago");
    assert_eq!((rows[0].spark.len(), rows[0].stale, rows[0].delayed), (30, false, false));
    r.advance(600);
    assert!(r.markets.rows()[0].stale, "a quote of a crypto source older than twice its interval");
    s.save_quote(&Quote { delayed: true, ts: 1_795_636_800, prev_close: Some(100.0), ..q(104.0, 1_795_636_800) }).unwrap();
    let row = &r.markets.rows()[0];
    assert!(row.json()["ticker"] == "BTC");
}

#[tokio::test]
async fn a_pass_evaluates_the_rules_of_the_assets_it_priced() {
    let (r, _src) = with(Script::crypto(vec![Ok(vec![q(100.0, T0)]), Ok(vec![q(94.0, T0 + 120)])])).await;
    let input = serde_json::from_value(serde_json::json!({"name": "BTC under 95", "ticker": "BTC", "condition": "price_below", "value": 95.0})).unwrap();
    r.markets.create_rule(input).unwrap();
    r.markets.set_rule_enabled("r1", true).unwrap();
    assert!(r.markets.poll_prices().await.is_empty(), "100 is over the line");
    r.advance(120);
    let raised = r.markets.poll_prices().await;
    assert_eq!(raised.len(), 1);
    assert_eq!(r.markets.store.event(&raised[0]).unwrap().kind, "rule");
    r.advance(120);
    assert!(r.markets.poll_prices().await.is_empty());
}
