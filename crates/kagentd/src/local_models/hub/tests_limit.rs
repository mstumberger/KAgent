//! The Hub's rate limit and the viewer client (datasets.md sections 3 and 10): a loopback fake, no network. The answers
//! are written from the documentation of the `RateLimit` header (facts F37), not recorded from the real Hub.

use serde_json::json;

use super::fake::FakeHub;
use super::{Hub, HubError};

const API: &str = "/api/datasets/author/name";

fn hub_for(fake: &FakeHub) -> (Hub, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (Hub::for_test(fake.base(), dir.path().join("token")), dir)
}

#[tokio::test]
async fn a_429_of_the_hub_is_limited_with_the_wait() {
    let fake = FakeHub::start().await;
    // From documentation, not recorded: the header shape of F37.
    fake.json(API, 429, json!({"error": "Too Many Requests"}));
    fake.header(API, "ratelimit", "\"api\";r=0;t=120");
    let (hub, _dir) = hub_for(&fake);
    let e = hub.get_json(API).await.err().unwrap();
    assert_eq!(e, HubError::Limited { bucket: Some("api".into()), wait_s: Some(120) });
    assert!(e.to_string().contains("try again in 120 s") && e.to_string().contains("api"), "{e}");
    // The same for the text of a card, a file at an address and a resolved file.
    assert_eq!(hub.get_text(API, 100).await.err().unwrap(), e);
    assert_eq!(hub.get_text_at(&format!("{}{API}", fake.base()), 100).await.err().unwrap(), e);
    assert_eq!(hub.get_json_capped(&format!("{}{API}", fake.base()), 1000).await.err().unwrap(), e);
    let url = format!("{}{API}", fake.base());
    assert_eq!(hub.open_url(&url, 0).await.err().unwrap(), e);
    let file = "/author/name/resolve/main/data.parquet";
    fake.json(file, 429, json!({}));
    fake.header(file, "ratelimit", "\"resolvers\";r=0;t=5");
    let e = hub.open_file("author/name", "data.parquet", 0).await.err().unwrap();
    assert_eq!(e, HubError::Limited { bucket: Some("resolvers".into()), wait_s: Some(5) });
}

#[tokio::test]
async fn a_429_without_header_says_a_few_minutes() {
    let fake = FakeHub::start().await;
    fake.json(API, 429, json!({}));
    let (hub, _dir) = hub_for(&fake);
    let e = hub.get_json(API).await.err().unwrap();
    assert_eq!(e, HubError::Limited { bucket: None, wait_s: None });
    assert!(e.to_string().contains("try again in a few minutes"), "{e}");
    // A header that is not the documented shape says the same, and its text is in no sentence.
    fake.header(API, "ratelimit", "<img src=x onerror=alert(1)>");
    let e = hub.get_json(API).await.err().unwrap();
    assert_eq!(e, HubError::Limited { bucket: None, wait_s: None });
    assert!(!e.to_string().contains("img"), "{e}");
}

#[tokio::test]
async fn the_github_clients_keep_their_own_refusal() {
    let fake = FakeHub::start().await;
    let path = "/repos/ggml-org/llama.cpp/releases/tags/b1";
    fake.json(path, 429, json!({"message": "rate limit"}));
    fake.header(path, "x-ratelimit-reset", "1798000000");
    fake.header(path, "ratelimit", "\"api\";r=0;t=120");
    let client = Hub::llama_for_test(fake.base());
    let e = client.get_json(path).await.err().unwrap();
    assert_eq!(e, HubError::RateLimited { reset: Some(1798000000) });
    assert!(e.to_string().contains("GitHub's rate limit is used up"), "{e}");
    // A download of a GitHub file keeps the plain status it had.
    assert_eq!(client.open_url(&format!("{}{path}", fake.base()), 0).await.err().unwrap(), HubError::Status(429));
}

#[tokio::test]
async fn the_viewer_client_never_sends_a_token() {
    let fake = FakeHub::start().await;
    fake.json("/api/datasets/author/name", 200, json!({"sha": "x"}));
    fake.json("/is-valid", 200, json!({"viewer": true}));
    let dir = tempfile::tempdir().unwrap();
    let token_file = dir.path().join("token");
    let hub = Hub::for_test(fake.base(), token_file.clone());
    hub.set_token("hf_test_token_value").await.unwrap();
    assert!(hub.token().await.is_some(), "the Hub client has a token");
    let viewer = Hub::viewer_for_test(fake.base());
    assert!(viewer.token().await.is_none(), "the viewer client has no token slot");
    hub.get_json("/api/datasets/author/name").await.unwrap();
    viewer.get_json("/is-valid?dataset=author/name").await.unwrap();
    viewer.get_json_capped(&format!("{}/is-valid", fake.base()), 1000).await.unwrap();
    let seen = fake.seen();
    let of = |p: &str| seen.iter().filter(|s| s.path == p).collect::<Vec<_>>();
    assert!(of("/api/datasets/author/name").iter().all(|s| s.authorization.is_some()), "the Hub gets the token (the test is meaningful)");
    assert_eq!(of("/is-valid").len(), 2);
    assert!(of("/is-valid").iter().all(|s| s.authorization.is_none()), "the viewer never gets it");
    // The production viewer is the one host, with no token slot.
    let real = Hub::viewer();
    assert_eq!(real.base, super::client::VIEWER_BASE);
    assert!(real.token().await.is_none());
}

#[tokio::test]
async fn a_capped_answer_above_its_cap_is_too_large() {
    let fake = FakeHub::start().await;
    fake.json("/big", 200, json!({"rows": "x".repeat(5000)}));
    let (hub, _dir) = hub_for(&fake);
    let url = format!("{}/big", fake.base());
    let e = hub.get_json_capped(&url, 1000).await.err().unwrap();
    assert_eq!(e, HubError::TooLarge(1000));
    // Above the cap is refused, below it is read, and the old call keeps its 1 MB.
    assert!(hub.get_json_capped(&url, 10_000).await.is_ok());
    assert!(hub.get_json("/big").await.is_ok());
    assert_eq!(HubError::TooLarge(super::client::VIEWER_CAP).to_string(), "the Hub's answer is larger than 2 MB");
    assert_eq!(HubError::TooLarge(super::client::API_CAP).to_string(), "the Hub's answer is larger than 1 MB");
}
