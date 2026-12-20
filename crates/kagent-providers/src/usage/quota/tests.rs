//! The mechanism of a quota endpoint: the kind, its guard, and the ask against a server on loopback standing in for openrouter.ai.
//! FIXTURES: from documentation (limits page, 2026-12-04), not recorded.

use chrono::Utc;
use serde_json::json;

use super::*;
use crate::config::ApiConfig;

pub(super) const KEY: &str = "sk-or-v1-FAKE-KEY-0123456789";

pub(super) fn provider(base: &str) -> ProviderEntry {
    ProviderEntry { id: "openrouter".into(), name: "OpenRouter".into(), template_id: "openrouter".into(), enabled: true, api: ApiConfig { base_url: base.into(), ..Default::default() }, api_key: KEY.into(), api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new(), caching: None, machine: None }
}

pub(super) fn answer() -> String {
    json!({"data": {"label": "...6ed", "limit": 10, "limit_remaining": 9.63, "usage": 0.37}}).to_string()
}

fn http_ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

/// A client whose `openrouter.ai` is the loopback server at `base`.
pub(super) fn client_for(base: &str) -> reqwest::Client {
    client_builder().resolve("openrouter.ai", base.trim_start_matches("http://").trim_end_matches("/v1").parse().unwrap()).build().unwrap()
}

#[test]
fn the_template_names_the_kind_and_only_the_template() {
    let store = crate::ProviderStore::builtin_catalog().unwrap();
    let t = store.templates.iter().find(|t| t.id == "openrouter").unwrap();
    assert_eq!(t.quota, Some(QuotaKind::OpenrouterKey));
    assert_eq!(serde_json::to_value(t).unwrap()["quota"], "openrouter_key");
    assert_eq!(QuotaKind::of(&provider("https://openrouter.ai/api"), &store.templates), Some(QuotaKind::OpenrouterKey));
    let by_hand = ProviderEntry { template_id: String::new(), ..provider("https://openrouter.ai/api") };
    assert_eq!(QuotaKind::of(&by_hand, &store.templates), None, "a provider with no template has no kind, even at openrouter.ai");
    assert!(store.templates.iter().filter(|t| t.id != "openrouter").all(|t| t.quota.is_none()), "no other template declares one");
    assert!(serde_json::from_value::<Template>(json!({"id": "x", "name": "x", "quota": "https://evil.example/key"})).is_err(), "a URL is not a kind");
}

#[test]
fn the_address_is_the_providers_own_origin_and_only_the_kinds_host() {
    let k = QuotaKind::OpenrouterKey;
    assert_eq!(k.url(&provider("https://openrouter.ai/api")).unwrap(), "https://openrouter.ai/api/v1/key");
    assert_eq!(k.url(&provider("https://openrouter.ai/api/v1/")).unwrap(), "https://openrouter.ai/api/v1/key");
    for bad in ["https://evil.example/api", "https://openrouter.ai.evil.example/api", "https://user@evil.example/api", "ftp://openrouter.ai/api", "not a url", "http://127.0.0.1:9/api"] {
        assert!(k.url(&provider(bad)).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn fetch_asks_with_the_key_as_a_bearer_and_maps_the_answer() {
    let (base, hits, seen) = crate::client::tests::serve_seen(http_ok(&answer())).await;
    let q = fetch(&client_for(&base), QuotaKind::OpenrouterKey, &provider("http://openrouter.ai/api"), Utc::now()).await.unwrap();
    assert_eq!(q.limits.len(), 1);
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    let req = seen.lock().unwrap()[0].to_lowercase();
    assert!(req.starts_with("get /api/v1/key ") && req.contains(&format!("authorization: bearer {}", KEY.to_lowercase())), "{req}");
}

#[tokio::test]
async fn no_key_no_provider_off_no_request() {
    let (base, hits, _) = crate::client::tests::serve_seen(http_ok(&answer())).await;
    let http = client_for(&base);
    let p = provider("http://openrouter.ai/api");
    for p in [ProviderEntry { api_key: String::new(), ..p.clone() }, ProviderEntry { enabled: false, ..p.clone() }, provider("http://evil.example/api")] {
        assert!(fetch(&http, QuotaKind::OpenrouterKey, &p, Utc::now()).await.is_err());
    }
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_the_key_does_not_travel() {
    let (target, target_hits, _) = crate::client::tests::serve_seen(http_ok(&answer())).await;
    let redirect = format!("HTTP/1.1 302 Found\r\nlocation: {target}/other\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    let (base, hits, _) = crate::client::tests::serve_seen(redirect).await;
    let e = fetch(&client_for(&base), QuotaKind::OpenrouterKey, &provider("http://openrouter.ai/api"), Utc::now()).await.unwrap_err();
    assert!(e.contains("redirect"), "{e}");
    assert_eq!((hits.load(std::sync::atomic::Ordering::SeqCst), target_hits.load(std::sync::atomic::Ordering::SeqCst)), (1, 0));
}

#[tokio::test]
async fn an_answer_over_the_size_limit_is_refused_and_bad_answers_are_sentences_without_the_key() {
    let big = format!("{{\"data\":{{\"label\":\"{}\"}}}}", "x".repeat(MAX_BODY + 10));
    let cases = [(http_ok(&big), "too large"), (http_ok("[1,2"), "not JSON"), (http_ok("{\"data\":3}"), "no data"), ("HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(), "refused the key"), ("HTTP/1.1 500 Oops\r\ncontent-length: 4\r\nconnection: close\r\n\r\nBODY".to_string(), "HTTP 500")];
    for (response, want) in cases {
        let (base, _, _) = crate::client::tests::serve_seen(response).await;
        let e = fetch(&client_for(&base), QuotaKind::OpenrouterKey, &provider("http://openrouter.ai/api"), Utc::now()).await.unwrap_err();
        assert!(e.contains(want), "{e} / {want}");
        assert!(!e.contains(KEY) && !e.contains("BODY") && !e.contains("127.0.0.1"), "{e}");
    }
    let e = fetch(&client_for("http://127.0.0.1:1"), QuotaKind::OpenrouterKey, &provider("http://openrouter.ai/api"), Utc::now()).await.unwrap_err();
    assert!(!e.contains(KEY), "{e}");
}
