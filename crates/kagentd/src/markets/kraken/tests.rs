use std::time::Duration;

use super::*;
use crate::web::fake::{Fake, Reply};

const TICKER: &str = include_str!("../fixtures/kraken-ticker.json");
const OHLC: &str = include_str!("../fixtures/kraken-ohlc.json");
const ERROR: &str = include_str!("../fixtures/kraken-error.json");

fn asset(t: &str) -> Asset {
    Asset { ticker: t.into(), name: String::new(), aliases: vec![], class: AssetClass::Crypto }
}

fn kraken(fake: &Fake) -> Kraken {
    Kraken::new(Transport { egress: fake.egress(), user_agent: "KAgent/test".into(), accept: "application/json".into(), timeout: Duration::from_secs(5) }, &fake.url(""))
}

#[test]
fn the_pairs_and_the_names_kraken_answers_with() {
    assert_eq!((pair_of("BTC"), pair_of("ETH"), pair_of("DOGE")), ("XBTUSD".to_string(), "ETHUSD".to_string(), "XDGUSD".to_string()));
    assert_eq!((normal("XXBTZUSD"), normal("XETHZUSD"), normal("SOLUSD")), ("XBTUSD".to_string(), "ETHUSD".to_string(), "SOLUSD".to_string()));
}

#[test]
fn the_recorded_ticker_answer_is_read() {
    let v: Value = serde_json::from_str(TICKER).unwrap();
    let q = read_ticker(&v, &[asset("BTC"), asset("ETH"), asset("SOL")], 1_795_824_000).unwrap();
    assert_eq!(q.len(), 2);
    let btc = q.iter().find(|q| q.ticker == "BTC").unwrap();
    assert_eq!((btc.price, btc.open, btc.delayed, btc.source.as_str()), (59654.9, Some(59323.2), false, "Kraken"));
    assert_eq!(q.iter().find(|q| q.ticker == "ETH").unwrap().price, 1652.14);
}

#[test]
fn the_recorded_candles_and_errors_are_read() {
    let c = read_ohlc(&serde_json::from_str(OHLC).unwrap()).unwrap();
    assert_eq!(c.len(), 40);
    assert_eq!(c.last().unwrap().day, "2026-11-29", "the candle still open");
    assert!(c.iter().all(|c| c.high >= c.low && c.volume > 0.0));
    assert!(c.windows(2).all(|w| w[0].day < w[1].day));
    assert!(matches!(read_ticker(&serde_json::from_str(ERROR).unwrap(), &[asset("NOPE")], 0), Err(SourceError::Unknown(_))));
    let limit = serde_json::json!({"error": ["EAPI:Rate limit exceeded"]});
    assert!(matches!(read_ohlc(&limit), Err(SourceError::Limit(_))));
    assert!(matches!(read_ohlc(&serde_json::json!({"error": [], "result": {}})), Err(SourceError::Down(_))));
}

#[tokio::test]
async fn quotes_and_candles_come_through_the_egress_and_an_unknown_pair_is_isolated() {
    let known = Reply::ok("application/json", TICKER.as_bytes());
    let unknown = Reply::ok("application/json", ERROR.as_bytes());
    let fake = Fake::start(&[("/0/public/Ticker", known), ("/0/public/OHLC", Reply::ok("application/json", OHLC.as_bytes()))]).await;
    let k = kraken(&fake);
    let q = k.quotes(&[asset("BTC"), asset("ETH")], 5).await.unwrap();
    assert_eq!(q.len(), 2);
    assert_eq!(fake.seen("/0/public/Ticker")[0].target, "/0/public/Ticker?pair=XBTUSD%2CETHUSD");
    assert_eq!(k.daily(&asset("BTC")).await.unwrap().len(), 40);
    assert_eq!(fake.seen("/0/public/OHLC")[0].target, "/0/public/OHLC?pair=XBTUSD&interval=1440");
    assert!(fake.admitted().iter().all(|u| u.starts_with("http://127.0.0.1")), "every request went through the egress");
    // A pair Kraken does not know: remembered, never asked again.
    let fake = Fake::start(&[("/0/public/Ticker", unknown)]).await;
    let k = kraken(&fake);
    assert!(k.quotes(&[asset("NOPE")], 5).await.unwrap().is_empty());
    assert!(k.quotes(&[asset("NOPE")], 6).await.unwrap().is_empty());
    assert_eq!(fake.seen("/0/public/Ticker").len(), 1);
    let down = Fake::start(&[("/0/public/Ticker", Reply::with(503, vec![], b"x")), ("/0/public/OHLC", Reply::with(429, vec![], b"x"))]).await;
    let k = kraken(&down);
    assert!(matches!(k.quotes(&[asset("BTC")], 1).await, Err(SourceError::Down(_))));
    assert!(matches!(k.daily(&asset("BTC")).await, Err(SourceError::Limit(_))));
}
