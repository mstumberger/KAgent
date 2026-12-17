//! A key's credit as a limit (usage.md section 10), against a server of the test's own standing in for openrouter.ai.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use kagent_providers::usage::{Level, Observation, Unit};
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;

use super::store::Counters;
use super::tests::at;
use super::UsageHub;

// FIXTURE: from OpenRouter's documentation (`GET /api/v1/key`), not recorded.
const KEY_ANSWER: &str = r#"{"data":{"label":"sk-or-v1-abc...xyz","limit":10.0,"usage":9.4,"limit_remaining":0.6,"is_free_tier":false}}"#;

/// A server on a free local port that answers every request with `response` (a whole HTTP response); counts and keeps what it got.
async fn serve_seen(response: String) -> (String, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let (counted, record) = (hits.clone(), seen.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (response, record) = (response.clone(), record.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let mut got = 0;
                while !String::from_utf8_lossy(&buf[..got]).contains("\r\n\r\n") {
                    let n = sock.read(&mut buf[got..]).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    got += n;
                }
                record.lock().unwrap().push(String::from_utf8_lossy(&buf[..got]).to_string());
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (base, hits, seen)
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// A hub with an `openrouter` provider whose host name resolves to a server that answers the key route with `answer`.
async fn hub_with(answer: &str) -> (tempfile::TempDir, Arc<UsageHub>, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>, broadcast::Receiver<kagent_core::protocol::AgentEvent>) {
    let (base, hits, seen) = serve_seen(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len())).await;
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    providers.add_from_template("openrouter", None, Some("http://openrouter.ai/api".into()), Some("sk-or-SECRET-KEY".into()), Default::default(), None).unwrap();
    providers.add_from_template("gemini", None, None, Some("sk-g".into()), Default::default(), None).unwrap();
    let addr = base.trim_start_matches("http://").trim_end_matches("/v1").to_string();
    let http = reqwest::Client::builder().resolve("openrouter.ai", addr.parse().unwrap()).build().unwrap();
    let (tx, rx) = broadcast::channel(16);
    let hub = UsageHub::with_http(Counters::memory().unwrap(), providers, Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults())), tx, http);
    (dir, hub, hits, seen, rx)
}

#[tokio::test]
async fn the_credit_of_the_key_becomes_a_limit_in_cents_from_the_provider() {
    let (_d, hub, hits, seen, mut rx) = hub_with(KEY_ANSWER).await;
    hub.refresh_credit("openrouter").await;
    let view = hub.view();
    let row = view["providers"].as_array().unwrap().iter().find(|p| p["id"] == "openrouter").unwrap();
    let credit = &row["limits"][0];
    assert_eq!((credit["id"].as_str(), credit["unit"].as_str(), credit["used"].as_u64(), credit["total"].as_u64(), credit["source"].as_str(), credit["level"].as_str()), (Some("credit"), Some("usd"), Some(940), Some(1000), Some("provider"), Some("nearlyOut")));
    assert_eq!(row["tightest"]["id"], "credit");
    assert!(credit["resetsAt"].is_null());
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    let req = seen.lock().unwrap()[0].to_lowercase();
    assert!(req.starts_with("get /api/v1/key ") && req.contains("authorization: bearer sk-or-secret-key"), "{req}");
    assert!(rx.try_recv().is_ok(), "a limit that appeared is told at once");
    // It stays: ten minutes later, with no new answer, it is still there (no TTL of a limit without a reset).
    assert_eq!(hub.provider_limits_at("openrouter", false, at(2030, 1, 1, 0, 0)).len(), 1);
    // The text never carries the key.
    assert!(!serde_json::to_string(&view).unwrap().contains("SECRET"));
    // The other providers have none, and no request went for them.
    assert!(view["providers"].as_array().unwrap().iter().find(|p| p["id"] == "gemini").unwrap()["limits"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_key_with_no_cap_has_no_limit_and_a_cap_that_went_away_removes_it() {
    let (_d, hub, _h, _s, _rx) = hub_with(KEY_ANSWER).await;
    hub.refresh_credit("openrouter").await;
    assert_eq!(hub.provider_limits_at("openrouter", false, at(2026, 11, 28, 9, 0)).len(), 1);
    let (_d2, hub2, _h2, _s2, _rx2) = hub_with(r#"{"data":{"label":"k","limit":null,"usage":3.2,"limit_remaining":null}}"#).await;
    hub2.refresh_credit("openrouter").await;
    assert!(hub2.provider_limits_at("openrouter", false, at(2026, 11, 28, 9, 0)).is_empty(), "no cap: nothing is invented");
    hub2.refresh_credit("gemini").await;
    assert!(hub2.provider_limits_at("gemini", false, at(2026, 11, 28, 9, 0)).is_empty(), "only OpenRouter has a credit endpoint");
}

#[tokio::test]
async fn it_is_asked_at_most_every_ten_minutes_and_at_once_after_a_402_or_a_429() {
    let (_d, hub, _hits, _s, _rx) = hub_with(KEY_ANSWER).await;
    let t = utc("2026-11-28T09:00:00Z");
    assert!(hub.credit_due("openrouter", t, false));
    assert!(!hub.credit_due("openrouter", t + Duration::minutes(9), false), "not before ten minutes");
    assert!(hub.credit_due("openrouter", t + Duration::minutes(10), false));
    // After a failure: not within 30 seconds of the last ask, else at once.
    assert!(!hub.credit_due("openrouter", t + Duration::minutes(10) + Duration::seconds(29), true));
    assert!(hub.credit_due("openrouter", t + Duration::minutes(10) + Duration::seconds(30), true));
    assert!(hub.credit_due("gemini", t, true), "every provider has its own clock");
}

#[tokio::test]
async fn an_answer_with_402_or_429_asks_for_the_credit_and_others_do_not() {
    let (_d, hub, hits, _s, _rx) = hub_with(KEY_ANSWER).await;
    let seen = |status| Observation { status, limits: vec![], seen: Utc::now() };
    for status in [200, 401, 500] {
        hub.observe("openrouter", seen(status));
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "other statuses do not ask");
    hub.observe("gemini", seen(429));
    hub.observe("openrouter", seen(402));
    for _ in 0..100 {
        if hits.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "a 402 of OpenRouter asked once; a 429 of another provider did not");
    hub.observe("openrouter", seen(429));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "within 30 seconds of the last ask: not again");
    let l = hub.provider_limits_at("openrouter", false, at(2026, 11, 28, 9, 0));
    assert_eq!((l[0].unit, l[0].level), (Unit::Usd, Level::NearlyOut));
}
