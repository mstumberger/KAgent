//! The attempt against fakes (mcp-client.md sections 9.5, 9.7 and 9.13): PKCE, `state`, the one-time listener, registration and the
//! hand-typed client. The "browser" is a test request that follows the fake authorization server's one redirect.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::Url;
use serde_json::json;

use super::discover::Approve;
use super::fake_as::browse;
use super::flow::{End, Start};
use super::sock_probe::{held, listening_inode};
use super::tests_discover::{confirm_of, two, Two};
use crate::mcp_client::config::Auth;

pub(crate) fn params(url: &str) -> BTreeMap<String, String> {
    Url::parse(url).unwrap().query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Through the confirmation to the address of the browser.
pub(crate) async fn to_browser(t: &Two) -> (String, i64) {
    let mut step = t.r.mcp.oauth_start("gozd", None).await.unwrap();
    if let Start::Confirm(c) = step {
        step = t.r.mcp.oauth_start("gozd", Some(Approve { origins: c.origins, local: false })).await.unwrap();
    }
    match step {
        Start::Browser { url, ends_at } => (url, ends_at),
        other => panic!("expected the browser, got {other:?}"),
    }
}

pub(crate) async fn signed_in(t: &Two) {
    let (url, _) = to_browser(t).await;
    assert_eq!(browse(&url).await.1, "You can close this tab.");
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::SignedIn));
}

/// The socket that listens on the redirect's port now: take it while the attempt is up, ask `gone` after it ended.
struct Socket(u64);

impl Socket {
    fn of(redirect: &str) -> Socket {
        Socket(listening_inode(Url::parse(redirect).unwrap().port().unwrap()))
    }

    /// Our listener's socket is no longer held. Not "a connect to the port fails": another test may bind the same number once it is
    /// free. Cancel and a new attempt are signals the task takes up a moment later, so this waits for it (at most 2 seconds).
    async fn gone(&self) -> bool {
        for _ in 0..100 {
            if !held(self.0) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }
}

fn challenge(verifier: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
}

#[tokio::test]
async fn the_sign_in_sends_pkce_state_and_the_canonical_resource_in_both_requests() {
    let t = two().await;
    let (url, ends_at) = to_browser(&t).await;
    let now = chrono::Utc::now().timestamp();
    assert!((now + 290..=now + 300).contains(&ends_at), "five minutes");
    let p = params(&url);
    assert!(url.starts_with(&format!("{}/authorize?", t.auth.base)), "{url}");
    let redirect = p["redirect_uri"].clone();
    let socket = Socket::of(&redirect);
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.contains("/kagent-oauth/") && redirect.len() > "http://127.0.0.1:1/kagent-oauth/".len() + 20, "{redirect}");
    assert_eq!((p["response_type"].as_str(), p["code_challenge_method"].as_str(), p["resource"].clone()), ("code", "S256", format!("{}/mcp", t.base)));
    assert_eq!((p["state"].len(), p["code_challenge"].len()), (43, 43), "32 random bytes; a SHA-256");
    assert!(!p.contains_key("scope"), "no scope named: none asked");
    let reg = t.auth.requests().into_iter().find(|r| r.path == "/register").expect("registered");
    assert_eq!(reg.method, "POST");
    assert_eq!(reg.json, json!({"client_name": "KAgent", "redirect_uris": [redirect], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none"}));
    assert_eq!(p["client_id"], format!("client-{}", 1), "the id the registration gave");
    assert_eq!(t.r.mcp.oauth_waiting("gozd"), Some(ends_at));
    assert_eq!(browse(&url).await, (200, "You can close this tab.".to_string()));
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::SignedIn));
    let token = t.auth.requests().into_iter().find(|r| r.path == "/token").expect("the code was exchanged");
    assert_eq!(challenge(&token.params["code_verifier"]), p["code_challenge"], "the verifier of that challenge");
    assert_eq!((token.params["grant_type"].as_str(), token.params["resource"].clone(), token.params["redirect_uri"].clone()), ("authorization_code", format!("{}/mcp", t.base), redirect.clone()));
    assert!(token.params["code_verifier"].len() >= 43);
    let rec = t.r.mcp.oauth.read("gozd").await.unwrap();
    assert!(rec.tokens.as_ref().is_some_and(|k| k.access.starts_with("access-") && k.refresh.is_some()) && rec.client.as_ref().is_some_and(|c| !c.by_hand));
    assert_eq!(t.r.mcp.server_config("gozd").unwrap().auth, Auth::Oauth);
    assert!(socket.gone().await, "the listener is closed after use");
    assert_eq!(t.r.mcp.oauth_waiting("gozd"), None);
    let (url2, _) = to_browser(&t).await;
    let p2 = params(&url2);
    assert!(p2["state"] != p["state"] && p2["code_challenge"] != p["code_challenge"] && p2["redirect_uri"] != redirect, "fresh per attempt");
    t.r.mcp.oauth_cancel("gozd");
}

#[tokio::test]
async fn a_wrong_state_or_a_stray_request_does_not_end_the_attempt() {
    let t = two().await;
    let (url, _) = to_browser(&t).await;
    let redirect = params(&url)["redirect_uri"].clone();
    for stray in [format!("{redirect}?code=injected&state=wrong"), format!("{redirect}?code=injected"), format!("{redirect}x?code=c&state={}", params(&url)["state"])] {
        assert_eq!(reqwest::get(&stray).await.unwrap().status().as_u16(), 400, "{stray}");
    }
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_millis(100)).await.unwrap(), None, "still waiting for the owner");
    assert_eq!(t.auth.count("/token"), 0, "no injected code was exchanged");
    assert_eq!(browse(&url).await.0, 200);
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::SignedIn));
}

#[tokio::test]
async fn the_listener_is_closed_after_the_time_limit_and_by_cancel_and_by_a_new_attempt() {
    let t = two().await;
    *t.r.mcp.oauth.limit.lock().unwrap() = Duration::from_millis(200);
    let (url, _) = to_browser(&t).await;
    let socket = Socket::of(&params(&url)["redirect_uri"]);
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::TimedOut));
    assert!(socket.gone().await, "closed after the time limit");
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::ZERO).await.unwrap(), Some(End::TimedOut), "the end is kept for the page");
    *t.r.mcp.oauth.limit.lock().unwrap() = Duration::from_secs(60);
    let (first, _) = to_browser(&t).await;
    let first = Socket::of(&params(&first)["redirect_uri"]);
    let (second, _) = to_browser(&t).await;
    let second = Socket::of(&params(&second)["redirect_uri"]);
    assert!(first.gone().await, "a new attempt closes the old one");
    assert!(t.r.mcp.oauth_cancel("gozd"));
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::Cancelled));
    assert!(second.gone().await, "closed by Cancel");
    assert_eq!(t.r.mcp.oauth.read("gozd").await.unwrap().tokens, None);
}

#[tokio::test]
async fn a_refusal_at_the_sign_in_page_fails_the_attempt_with_its_code() {
    let t = two().await;
    t.auth.with(|a| a.deny = true);
    let (url, _) = to_browser(&t).await;
    assert_eq!(browse(&url).await.0, 200);
    let end = t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap().unwrap();
    assert_eq!(end, End::Failed("the sign-in server said: access_denied".into()));
}

#[tokio::test]
async fn without_a_registration_endpoint_the_owner_types_the_client_id_for_the_redirect_he_was_shown() {
    let t = two().await;
    t.auth.with(|a| {
        a.meta.insert("registration_endpoint".into(), serde_json::Value::Null);
    });
    assert!(t.r.mcp.oauth_client("gozd", "mine", None).await.unwrap_err().contains("press Sign in first"));
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    let yes = Some(Approve { origins: c.origins, local: false });
    let Start::Client { redirect, auth_origin } = t.r.mcp.oauth_start("gozd", yes).await.unwrap() else { panic!("the client form") };
    assert_eq!(auth_origin, t.auth.base);
    let Start::Client { redirect: again, .. } = t.r.mcp.oauth_start("gozd", None).await.unwrap() else { panic!() };
    assert_eq!(redirect, again, "the redirect to register is chosen once");
    assert!(t.r.mcp.oauth_client("gozd", "has space", None).await.is_err());
    t.r.mcp.oauth_client("gozd", "my-client", Some("my-secret-1234")).await.unwrap();
    let Start::Browser { url, .. } = t.r.mcp.oauth_start("gozd", None).await.unwrap() else { panic!("the browser") };
    let p = params(&url);
    assert_eq!((p["client_id"].as_str(), p["redirect_uri"].as_str()), ("my-client", redirect.as_str()), "exactly the registered redirect");
    assert_eq!(t.auth.count("/register"), 0);
    assert_eq!(browse(&url).await.0, 200);
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::SignedIn));
    let token = t.auth.requests().into_iter().find(|r| r.path == "/token").unwrap();
    assert_eq!((token.params["client_id"].as_str(), token.params["client_secret"].as_str()), ("my-client", "my-secret-1234"));
}

#[tokio::test]
async fn the_2025_03_26_fallback_register_that_fails_asks_for_a_client_by_hand() {
    let t = two().await;
    t.mcp.with(|c| {
        c.www_authenticate = Some("Bearer".into());
        c.as_meta = None;
    });
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    let started = t.r.mcp.oauth_start("gozd", Some(Approve { origins: c.origins, local: false })).await.unwrap();
    assert!(matches!(started, Start::Client { .. }), "the fake MCP has no /register: {started:?}");
}

#[tokio::test]
async fn the_card_shows_the_state_of_the_sign_in_and_never_a_token_or_the_browsers_address() {
    let t = two().await;
    let card = |v: serde_json::Value| v["servers"].as_array().unwrap().iter().find(|s| s["name"] == "gozd").unwrap().clone();
    let before = card(t.r.mcp.view());
    assert_eq!((before["auth"].as_str(), before["oauth"]["state"].as_str()), (Some("oauth"), Some("sign-in")));
    let (url, ends_at) = to_browser(&t).await;
    let waiting = t.r.mcp.view();
    assert_eq!((card(waiting.clone())["oauth"]["state"].as_str(), card(waiting.clone())["oauth"]["endsAt"].as_i64()), (Some("waiting"), Some(ends_at)));
    assert!(!waiting.to_string().contains(&params(&url)["state"]) && !waiting.to_string().contains("authorize"), "the browser's address is the owner's route's only");
    assert_eq!(browse(&url).await.0, 200);
    assert_eq!(t.r.mcp.oauth_wait("gozd", Duration::from_secs(5)).await.unwrap(), Some(End::SignedIn));
    let after = t.r.mcp.view();
    let o = card(after.clone())["oauth"].clone();
    assert_eq!((o["state"].as_str(), o["renews"].as_bool(), o["authOrigin"].as_str()), (Some("signed-in"), Some(true), Some(t.auth.base.as_str())));
    assert!(o["until"].as_i64().is_some_and(|u| u > chrono::Utc::now().timestamp()));
    let tok = t.r.mcp.oauth.read("gozd").await.unwrap().tokens.unwrap();
    assert!(!after.to_string().contains(&tok.access) && !after.to_string().contains(tok.refresh.as_deref().unwrap()));
    let mut plain = super::super::http_tests::remote("plain", &t.base, &["Authorization"]);
    plain.enabled = false;
    t.r.mcp.cfg.lock().unwrap().servers.push(plain);
    t.r.mcp.make_server("plain");
    let v = t.r.mcp.view();
    let p = v["servers"].as_array().unwrap().iter().find(|s| s["name"] == "plain").unwrap().clone();
    assert_eq!((p["auth"].as_str(), p["oauth"].is_null()), (Some("headers"), true), "a server with the owner's header has no sign-in");
}
