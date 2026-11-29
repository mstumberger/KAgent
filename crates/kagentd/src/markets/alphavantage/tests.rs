use std::time::Duration;

use super::*;
use crate::web::fake::{Fake, Reply};

const QUOTE: &str = include_str!("../fixtures/alphavantage-quote.json");
const DAILY: &str = include_str!("../fixtures/alphavantage-daily.json");
const LIMIT: &str = include_str!("../fixtures/alphavantage-limit.json");
const UNKNOWN: &str = include_str!("../fixtures/alphavantage-unknown.json");

fn nvda() -> Asset {
    Asset { ticker: "NVDA".into(), name: String::new(), aliases: vec![], class: AssetClass::Stock }
}

fn av(fake: &Fake, key: Option<&str>) -> (AlphaVantage, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("market-data.secret");
    if let Some(k) = key {
        std::fs::write(&file, k).unwrap();
    }
    let transport = Transport { egress: fake.egress(), user_agent: "KAgent/test".into(), accept: "application/json".into(), timeout: Duration::from_secs(5) };
    (AlphaVantage::new(transport, &fake.url(""), TokenStore::File(file)), dir)
}

#[test]
fn a_quote_is_delayed_and_says_which_close() {
    let q = read_quote(&serde_json::from_str(QUOTE).unwrap(), "NVDA").unwrap();
    assert_eq!((q.price, q.prev_close, q.delayed), (183.41, Some(178.2), true));
    assert_eq!(q.note, "delayed: close of 2026-11-27");
    assert_eq!(super::super::prices::day_of(q.ts), "2026-11-27");
    assert!(matches!(read_quote(&serde_json::json!({"Global Quote": {}}), "ZZZ"), Err(SourceError::Unknown(_))));
}

#[test]
fn the_daily_series_is_oldest_first_and_notes_are_not_data() {
    let c = read_daily(&serde_json::from_str(DAILY).unwrap()).unwrap();
    assert_eq!((c.len(), c[0].day.as_str(), c[2].close), (3, "2026-11-25", 183.41));
    assert!(matches!(refusal(&serde_json::from_str(LIMIT).unwrap()), Some(SourceError::Limit(_))));
    assert!(matches!(refusal(&serde_json::from_str(UNKNOWN).unwrap()), Some(SourceError::Unknown(_))));
    assert!(matches!(refusal(&serde_json::json!({"Note": "x"})), Some(SourceError::Limit(_))));
    assert!(matches!(read_daily(&serde_json::from_str(LIMIT).unwrap()), Err(SourceError::Down(_))));
}

#[tokio::test]
async fn without_a_key_nothing_is_asked_and_with_one_it_goes_in_the_query_only() {
    let fake = Fake::start(&[("/query", Reply::ok("application/json", QUOTE.as_bytes()))]).await;
    let (none, _d) = av(&fake, None);
    assert!(!none.ready().await);
    assert_eq!(none.quotes(&[nvda()], 0).await, Err(SourceError::NoKey));
    assert!(fake.requests().is_empty(), "no key, no request");
    let (some, _d) = av(&fake, Some("DEMOKEY123456789"));
    assert!(some.ready().await);
    let q = some.quotes(&[nvda()], 0).await.unwrap();
    assert_eq!(q[0].price, 183.41);
    assert_eq!(fake.seen("/query")[0].target, "/query?function=GLOBAL_QUOTE&symbol=NVDA&apikey=DEMOKEY123456789");
    let limit = Fake::start(&[("/query", Reply::ok("application/json", LIMIT.as_bytes()))]).await;
    let (s, _d) = av(&limit, Some("DEMOKEY123456789"));
    let e = s.daily(&nvda()).await.unwrap_err();
    assert!(matches!(e, SourceError::Limit(_)) && !e.to_string().contains("DEMOKEY"), "{e}");
    assert_eq!(s.budget(), Budget { per_min: 1, per_day: Some(25) });
}
