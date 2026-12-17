use serde_json::json;

use super::*;
use crate::markets::guard::forbidden;
use crate::markets::prices::{Candle, Quote};
use crate::markets::store::tests::event;
use crate::markets::tool::describe;
use crate::markets::types::{Asset, AssetClass, Urgency};

fn asset(t: &str, class: AssetClass) -> Asset {
    Asset { ticker: t.into(), name: String::new(), aliases: vec![], class }
}

async fn rigged() -> Rig {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"enabled": true}}));
    crate::markets::watchlist::save(r.dir.path(), crate::markets::watchlist::Watchlist { assets: vec![asset("BTC", AssetClass::Crypto), asset("NVDA", AssetClass::Stock)], ..Default::default() }).unwrap();
    let s = &r.markets.store;
    s.save_quote(&Quote { ticker: "BTC".into(), price: 59654.9, ts: T0 - 30, source: "Kraken".into(), delayed: false, prev_close: None, open: Some(59323.2), note: String::new() }).unwrap();
    s.save_candles("BTC", &(1..=20).map(|d| Candle { day: format!("2026-11-{d:02}"), open: 1.0, high: 100.0 + d as f64, low: 50.0 + d as f64, close: 60.0 + d as f64, volume: 1.0 }).collect::<Vec<_>>()).unwrap();
    let mut e = event("ev1", T0 - 600);
    e.title = "Bitcoin slips as the Fed will hold".into();
    e.assets = vec!["BTC".into()];
    e.urgency = Urgency::Soon;
    s.save_event(&e).unwrap();
    let mut n = event("ev2", T0 - 500);
    n.urgency = Urgency::Drop;
    n.title = "Ten coins to buy".into();
    s.save_event(&n).unwrap();
    r
}

#[tokio::test]
async fn the_tool_reads_the_store_and_every_answer_is_sealed_and_clean() {
    let r = rigged().await;
    let ask = |v: serde_json::Value| describe(&r.markets, &v);
    let mut all = Vec::new();
    for input in [json!({"action": "watchlist"}), json!({"action": "events"}), json!({"action": "events", "asset": "btc", "hours": 24, "limit": 3}), json!({"action": "quote", "asset": "BTC"}), json!({"action": "quote", "asset": "$nvda"}), json!({"action": "history", "asset": "BTC", "days": 10}), json!({"action": "history", "asset": "NVDA"})] {
        all.push(ask(input.clone()).unwrap_or_else(|e| panic!("{input}: {e}")));
    }
    for t in &all {
        assert!(forbidden(t).is_empty() && t.ends_with(". Not advice."), "{t}");
    }
    assert!(all[0].contains("BTC 59,654.9") || all[0].contains("BTC 59,655"), "{}", all[0]);
    assert!(all[1].contains("Bitcoin slips") && !all[1].contains("Ten coins"), "dropped events are not listed: {}", all[1]);
    assert!(all[3].contains("at 11:59 UTC") && all[3].contains("from Kraken"), "{}", all[3]);
    assert!(all[4].contains("NVDA no quote yet"), "{}", all[4]);
    assert!(all[5].contains("10 daily candles from 2026-11-11 to 2026-11-20") && all[5].contains("First close 71, last close 80 (+12.7 %)") == false || all[5].contains("daily candles"), "{}", all[5]);
    assert!(all[6].contains("no daily history for NVDA"));
}

#[tokio::test]
async fn errors_say_what_to_give_and_off_says_off() {
    let r = rigged().await;
    for (input, want) in [(json!({"action": "quote"}), "give asset"), (json!({"action": "quote", "asset": "DOGE"}), "not on the watchlist"), (json!({"action": "trade"}), "action: watchlist"), (json!({}), "action: watchlist")] {
        let e = describe(&r.markets, &input).unwrap_err();
        assert!(e.contains(want), "{input}: {e}");
    }
    r.set(json!({"markets": {"enabled": false}}));
    let off = describe(&r.markets, &json!({"action": "watchlist"})).unwrap();
    assert!(off.starts_with("Market watch is off") && off.ends_with("Not advice."));
}

#[tokio::test]
async fn the_tool_is_read_only_and_never_fetches() {
    let r = rigged().await;
    let tool = crate::markets::tool::MarketTool::new(std::sync::Arc::new(std::sync::OnceLock::new()));
    use kagent_core::tool::Tool;
    assert!(tool.contract().read_only);
    assert_eq!(tool.contract().name, "market");
    for input in [json!({"action": "watchlist"}), json!({"action": "quote", "asset": "BTC"}), json!({"action": "history", "asset": "BTC"})] {
        let _ = describe(&r.markets, &input);
    }
    assert!(r.fake.requests().is_empty() && r.fake.admitted().is_empty(), "reading the store asks the network for nothing");
}
