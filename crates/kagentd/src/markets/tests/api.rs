use serde_json::json;

use super::*;
use crate::markets::store::tests::event;
use crate::markets::types::{Source, Urgency};
use crate::web::fake::Reply;

fn asset(t: &str, class: &str) -> serde_json::Value {
    json!({"ticker": t, "name": t, "aliases": [], "class": class})
}

#[tokio::test]
async fn the_watchlist_is_saved_cleaned_and_a_bad_one_is_refused() {
    let r = rig(&[]).await;
    let out = r.markets.put_watchlist(json!({"assets": [asset("btc", "crypto"), asset("NVDA", "stock")]})).unwrap();
    assert_eq!(out["assets"][0]["ticker"], "BTC");
    assert_eq!(r.markets.watchlist().assets.len(), 2);
    for bad in [json!({"assets": [asset("BTC", "crypto"), asset("btc", "crypto")]}), json!({"assets": [asset("A B", "crypto")]}), json!({"assets": [asset("X", "bond")]}), json!({"assets": "none"}), json!({})] {
        assert!(r.markets.put_watchlist(bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(r.markets.watchlist().assets.len(), 2, "a refused list changes nothing");
}

#[tokio::test]
async fn events_are_filtered_by_urgency_asset_and_type() {
    let r = rig(&[]).await;
    let mk = |id: &str, urgency: Urgency, assets: &[&str], types: &[&str], kind: &str| {
        let mut e = event(id, T0 - 100);
        e.urgency = urgency;
        e.assets = assets.iter().map(|s| s.to_string()).collect();
        e.types = types.iter().map(|s| s.to_string()).collect();
        e.kind = kind.into();
        e.sources = vec![Source { feed: "a".into(), feed_name: "A".into(), link: "https://a.example/1".into(), title: "T".into(), ts: T0 }];
        r.markets.store.save_event(&e).unwrap();
    };
    mk("e1", Urgency::Now, &["BTC"], &["hack"], "news");
    mk("e2", Urgency::Soon, &["NVDA"], &["earnings"], "news");
    mk("e3", Urgency::Now, &["BTC"], &[], "price");
    let ids = |v: serde_json::Value| -> Vec<String> { v["events"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect() };
    assert_eq!(ids(r.markets.events_json(None, None, None, 100).unwrap()).len(), 3);
    assert_eq!(ids(r.markets.events_json(Some("now"), None, None, 100).unwrap()).len(), 2);
    assert_eq!(ids(r.markets.events_json(None, Some("nvda"), None, 100).unwrap()), ["e2"]);
    assert_eq!(ids(r.markets.events_json(Some("now"), Some("BTC"), Some("hack"), 100).unwrap()), ["e1"]);
    assert_eq!(ids(r.markets.events_json(None, None, Some("price"), 100).unwrap()), ["e3"]);
    assert_eq!(ids(r.markets.events_json(None, None, None, 1).unwrap()).len(), 1);
    assert!(r.markets.events_json(Some("loud"), None, None, 10).is_err() && r.markets.events_json(None, None, Some("nonsense"), 10).is_err());
    let one = &r.markets.events_json(None, Some("NVDA"), None, 10).unwrap()["events"][0];
    assert!(one["details"].as_str().unwrap().ends_with("Not advice.") && one["sourceCount"] == 1);
}

#[tokio::test]
async fn the_state_lists_the_starter_feeds_with_their_switches_and_what_happened_to_each() {
    let r = rig(&[]).await;
    r.set(json!({"markets": {"feeds": {"disabled": ["decrypt"], "custom": [{"id": "mine", "name": "Mine", "url": "https://x.example/rss"}]}}}));
    let v = r.markets.view().await;
    let feeds = v["feeds"].as_array().unwrap();
    assert_eq!(feeds.len(), 10);
    assert_eq!(feeds.iter().find(|f| f["id"] == "decrypt").unwrap()["enabled"], false);
    assert_eq!(feeds.iter().find(|f| f["id"] == "mine").unwrap()["custom"], true);
    assert!(feeds.iter().all(|f| !f["note"].as_str().unwrap().is_empty()));
    assert_eq!((v["enabled"].as_bool(), v["activeFeeds"].as_u64(), v["stocksKey"]["configured"].as_bool()), (Some(false), Some(9), Some(false)));
}

#[tokio::test]
async fn test_says_whether_an_address_is_a_feed_and_a_local_address_is_refused() {
    let body = "<rss><channel><title>Mine</title><item><title>Fed holds rates</title><link>https://x.example/1</link></item></channel></rss>";
    let r = rig(&[("/feed", Reply::ok("text/xml", body.as_bytes())), ("/page", Reply::ok("text/html", b"<html><body>hello</body></html>"))]).await;
    let ok = r.markets.test_feed(&r.fake.url("/feed")).await;
    assert_eq!((ok["ok"].as_bool(), ok["title"].as_str(), ok["items"].as_u64(), ok["newest"].as_str()), (Some(true), Some("Mine"), Some(1), Some("Fed holds rates")));
    let page = r.markets.test_feed(&r.fake.url("/page")).await;
    assert_eq!(page["ok"], false);
    assert!(page["error"].as_str().unwrap().contains("not a feed"));
    for url in ["http://127.0.0.1:9/x", "ftp://x.example/feed", "http://localhost/feed", "not an address", "http://user:pw@x.example/feed", "http://169.254.169.254/latest"] {
        assert_eq!(r.markets.test_feed(url).await["ok"], false, "{url}");
    }
}

#[tokio::test]
async fn the_stock_key_is_stored_never_shown_and_has_no_sibling_for_a_trading_key() {
    let r = rig(&[]).await;
    r.markets.key_file.set(r.dir.path().join("market-data.secret")).unwrap();
    assert!(r.markets.put_key(json!({"key": "short"})).await.is_err());
    assert!(r.markets.put_key(json!({"key": "has a space in it 123456"})).await.is_err());
    r.markets.put_key(json!({"key": "ABCDEF1234567890"})).await.unwrap_or_else(|_| panic!("stored"));
    let v = r.markets.view().await;
    assert_eq!(v["stocksKey"], json!({"configured": true}));
    assert!(!v.to_string().contains("ABCDEF1234567890"), "the key is never in an answer");
    r.markets.clear_key().await.unwrap_or_else(|_| panic!("cleared"));
    assert_eq!(r.markets.view().await["stocksKey"]["configured"], false);
}
