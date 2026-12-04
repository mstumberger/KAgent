//! The tokens in use against fakes (mcp-client.md sections 9.2, 9.8 and 9.13): the Bearer header on every request to the server's own
//! origin and nowhere else, renewal before expiry and on a `401`, rotation, two renewals at once, the refused renewal, `403`, Sign out,
//! a tool call that never starts a sign-in, and the secrets in no text that leaves the module.

use std::time::Duration;

use reqwest::{Method, Url};
use serde_json::json;

use super::tests_discover::{two, Two};
use super::tests_flow::signed_in;
use crate::mcp_client::config::{Auth, ServerConfig};
use crate::mcp_client::http_fake::{start, Style};
use crate::mcp_client::http_wire::HttpWire;
use crate::mcp_client::State;

async fn connect(t: &Two) {
    t.r.mcp.cfg.lock().unwrap().server_mut("gozd").unwrap().enabled = true;
    t.r.mcp.ensure_running("gozd").await.unwrap();
}

async fn tokens(t: &Two) -> super::Tokens {
    t.r.mcp.oauth.read("gozd").await.unwrap().tokens.expect("signed in")
}

fn refreshes(t: &Two) -> usize {
    t.auth.requests().iter().filter(|r| r.path == "/token" && r.params.get("grant_type").map(String::as_str) == Some("refresh_token")).count()
}

#[tokio::test]
async fn the_bearer_goes_on_every_request_to_the_servers_own_origin() {
    let t = two().await;
    signed_in(&t).await;
    let tok = tokens(&t).await;
    t.mcp.rec.lock().unwrap().clear();
    t.mcp.with(|c| c.session = true);
    connect(&t).await;
    assert_eq!(t.r.mcp.state_of("gozd"), State::Running);
    assert_eq!(t.r.mcp.call("gozd", "echo", json!({"text": "hi"}), None).await.unwrap().text, "echo: hi");
    let seen_a = |m: &str| t.mcp.requests().iter().any(|r| r.method == m);
    for _ in 0..100 {
        if seen_a("GET") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    t.r.mcp.stop("gozd", State::Off).await;
    for _ in 0..100 {
        if seen_a("DELETE") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen = t.mcp.requests();
    let kinds: Vec<String> = seen.iter().map(|r| format!("{} {}", r.method, r.body["method"].as_str().unwrap_or(""))).collect();
    for want in ["POST initialize", "POST notifications/initialized", "POST tools/list", "POST tools/call", "GET ", "DELETE "] {
        assert!(kinds.iter().any(|k| k == want), "{want} in {kinds:?}");
    }
    for r in &seen {
        assert_eq!(r.headers.get("authorization"), Some(&format!("Bearer {}", tok.access)), "EVERY request carries it: {} {}", r.method, r.path);
        assert!(!r.path.contains(&tok.access));
    }
    for r in t.auth.requests() {
        assert!(!r.params.values().any(|v| *v == tok.access) && !r.json.to_string().contains(&tok.access), "the access token never goes to the sign-in server: {}", r.path);
    }
}

#[tokio::test]
async fn the_token_never_goes_to_another_origin_or_after_a_redirect() {
    let t = two().await;
    signed_in(&t).await;
    connect(&t).await;
    let (other, other_base) = start(Style::Json).await;
    let wire = HttpWire::new(Url::parse(&format!("{}/mcp", t.base)).unwrap(), true, &Default::default(), t.r.mcp.deps.admit.clone(), Some(t.r.mcp.bearer_of("gozd")), 1 << 20).unwrap();
    let elsewhere = Url::parse(&format!("{other_base}/mcp")).unwrap();
    let err = wire.call(Method::GET, &elsewhere, None, None, None, true, None).await.err().expect("refused");
    assert!(format!("{err:?}").contains("the token goes to the server's own address only"), "{err:?}");
    t.mcp.with(|c| c.redirect_to = Some(format!("{other_base}/mcp")));
    let e = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    assert!(e.contains("the token was not sent there"), "{e}");
    assert!(other.requests().is_empty(), "the other origin saw no request at all: {:?}", other.requests());
}

#[tokio::test]
async fn the_token_is_renewed_before_it_expires_and_a_rotated_refresh_token_replaces_the_old_one() {
    let t = two().await;
    t.auth.with(|a| a.expires_in = Some(30));
    signed_in(&t).await;
    let first = tokens(&t).await;
    t.auth.with(|a| a.expires_in = Some(3600));
    t.mcp.rec.lock().unwrap().clear();
    connect(&t).await;
    let now = tokens(&t).await;
    assert_eq!(refreshes(&t), 1, "within the margin: renewed before the first request");
    assert!(now.access != first.access && now.refresh.is_some() && now.refresh != first.refresh, "rotated: the new refresh token is kept");
    assert!(t.mcp.requests().iter().all(|r| r.headers.get("authorization") == Some(&format!("Bearer {}", now.access))), "the old token was never sent");
    let refresh = t.auth.requests().into_iter().find(|r| r.params.get("grant_type").map(String::as_str) == Some("refresh_token")).unwrap();
    assert_eq!((refresh.params["resource"].clone(), refresh.params["refresh_token"].clone()), (format!("{}/mcp", t.base), first.refresh.unwrap()), "resource in the refresh too");
    t.auth.with(|a| a.keep_refresh = true);
    let kept = now.refresh.clone();
    t.r.mcp.oauth_renew("gozd", &now.access).await.unwrap();
    assert_eq!(tokens(&t).await.refresh, kept, "an answer without a refresh token keeps the old one");
}

#[tokio::test]
async fn a_401_renews_once_and_repeats_the_request_once() {
    let t = two().await;
    signed_in(&t).await;
    connect(&t).await;
    let old = tokens(&t).await.access;
    t.auth.accept.lock().unwrap().clear();
    assert_eq!(t.r.mcp.call("gozd", "echo", json!({"text": "again"}), None).await.unwrap().text, "echo: again");
    assert_eq!(refreshes(&t), 1);
    let calls: Vec<String> = t.mcp.requests().iter().filter(|r| r.body["method"] == "tools/call").map(|r| r.headers["authorization"].clone()).collect();
    assert_eq!(calls, [format!("Bearer {old}"), format!("Bearer {}", tokens(&t).await.access)], "once with the old, once with the new");
}

#[tokio::test]
async fn two_renewals_at_once_spend_the_refresh_token_once() {
    let t = two().await;
    signed_in(&t).await;
    connect(&t).await;
    let old = tokens(&t).await;
    t.auth.with(|a| a.refresh_delay = Duration::from_millis(300));
    let (a, b) = tokio::join!(t.r.mcp.oauth_renew("gozd", &old.access), t.r.mcp.oauth_renew("gozd", &old.access));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a, b, "the second waited and took the token the first renewed");
    assert_eq!(refreshes(&t), 1, "one refresh, so the rotated refresh token is not spent twice");
    let now = tokens(&t).await;
    assert!(now.access == a && now.refresh.is_some() && now.refresh != old.refresh);
    // Two calls of the model at once that both meet a 401.
    t.auth.accept.lock().unwrap().clear();
    let (x, y) = tokio::join!(t.r.mcp.call("gozd", "echo", json!({"text": "x"}), None), t.r.mcp.call("gozd", "echo", json!({"text": "y"}), None));
    assert_eq!((x.unwrap().text, y.unwrap().text), ("echo: x".to_string(), "echo: y".to_string()));
    assert_eq!(refreshes(&t), 2, "one more refresh for both calls");
    assert_eq!(t.r.mcp.state_of("gozd"), State::Running);
}

#[tokio::test]
async fn a_refused_renewal_is_sign_in_again_once_without_a_loop_or_a_browser() {
    let t = two().await;
    signed_in(&t).await;
    connect(&t).await;
    let mut events = t.r.events.subscribe();
    t.auth.with(|a| a.refuse_refresh = true);
    t.auth.accept.lock().unwrap().clear();
    let e = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    assert!(e.contains("sign in again") && e.contains("sign in to gozd in Settings -> MCP servers"), "{e}");
    for _ in 0..100 {
        if matches!(t.r.mcp.state_of("gozd"), State::SignIn(_)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(matches!(t.r.mcp.state_of("gozd"), State::SignIn(ref w) if w.contains("sign in again")), "{:?}", t.r.mcp.state_of("gozd"));
    let rec = t.r.mcp.oauth.read("gozd").await.unwrap();
    assert!(rec.tokens.is_none() && rec.again);
    let before = t.mcp.requests().len();
    let again = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    assert!(again.contains("sign in to gozd"), "{again}");
    assert_eq!(t.mcp.requests().len(), before, "nothing is asked of the server while it waits");
    assert_eq!((refreshes(&t), t.auth.count("/authorize")), (1, 1), "no loop, and never a new sign-in by itself");
    assert_eq!(t.r.mcp.oauth_waiting("gozd"), None, "no listener");
    let mut notices = 0;
    while let Ok(ev) = events.try_recv() {
        if format!("{ev:?}").contains("sign in again") {
            notices += 1;
        }
    }
    assert_eq!(notices, 1, "one notice");
}

#[tokio::test]
async fn a_403_is_missing_permission_without_a_renewal() {
    let t = two().await;
    signed_in(&t).await;
    connect(&t).await;
    t.mcp.with(|c| c.forbidden = true);
    let e = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    assert!(e.contains("the server refused: missing permission (HTTP 403)"), "{e}");
    assert_eq!(refreshes(&t), 0);
}

#[tokio::test]
async fn sign_out_revokes_and_deletes_the_tokens_and_keeps_the_owners_yes() {
    let t = two().await;
    signed_in(&t).await;
    connect(&t).await;
    let tok = tokens(&t).await;
    t.r.mcp.oauth_logout("gozd").await.unwrap();
    let revoke = t.auth.requests().into_iter().find(|r| r.path == "/revoke").expect("revoked");
    assert_eq!(revoke.params.get("token"), tok.refresh.as_ref(), "the refresh token is revoked");
    let rec = t.r.mcp.oauth.read("gozd").await.unwrap();
    assert!(rec.tokens.is_none() && rec.client.is_none() && !rec.approved.is_empty());
    assert!(matches!(t.r.mcp.state_of("gozd"), State::SignIn(_)));
    assert!(t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err().contains("sign in to gozd"));
    assert!(t.r.mcp.redact(&tok.access).contains("<redacted"), "a deleted token is still redacted");
}

#[tokio::test]
async fn a_tool_call_that_meets_a_401_never_starts_a_sign_in() {
    let t = two().await;
    t.r.mcp.cfg.lock().unwrap().server_mut("gozd").unwrap().enabled = true;
    let e = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    assert!(e.starts_with("the server asks you to sign in: sign in to gozd in Settings -> MCP servers (or: kagent mcp login gozd)"), "{e}");
    assert!(t.mcp.requests().is_empty(), "a signed-out oauth server is not even asked");
    // A server added without headers and without a sign-in, whose server answers 401.
    {
        let mut cfg = t.r.mcp.cfg.lock().unwrap();
        let s: &mut ServerConfig = cfg.server_mut("gozd").unwrap();
        s.auth = Auth::Headers;
    }
    t.r.mcp.restart("gozd").await.unwrap_err();
    assert!(matches!(t.r.mcp.state_of("gozd"), State::SignIn(ref w) if w == "the server asks you to sign in"));
    assert!(t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err().contains("sign in to gozd"));
    assert!(t.auth.requests().is_empty() && t.r.mcp.oauth_waiting("gozd").is_none(), "no discovery, no listener, no browser");
    assert_eq!(t.mcp.requests().iter().filter(|r| r.path.starts_with("/.well-known")).count(), 0);
}

#[tokio::test]
async fn the_secrets_are_in_no_view_log_event_error_or_file_of_the_module() {
    let t = two().await;
    t.auth.with(|a| a.issue_secret = true);
    let mut events = t.r.events.subscribe();
    signed_in(&t).await;
    connect(&t).await;
    let rec = t.r.mcp.oauth.read("gozd").await.unwrap();
    let tok = rec.tokens.clone().unwrap();
    let secret = rec.client.clone().unwrap().secret.expect("a secret was issued anyway");
    let secrets = [tok.access.clone(), tok.refresh.clone().unwrap(), secret.clone()];
    // The server echoes the token back in an error: it is redacted.
    t.mcp.with(|c| {
        c.post_status = Some(400);
        c.error_text = format!("bad token {}", tok.access);
    });
    let out = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap();
    t.mcp.with(|c| c.post_status = None);
    t.auth.with(|a| a.refuse_refresh = true);
    t.auth.accept.lock().unwrap().clear();
    let err = t.r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    let mut everything = vec![out.text, err, t.r.mcp.view().to_string(), t.r.mcp.log_tail("gozd", 100).join("\n"), format!("{rec:?}")];
    while let Ok(ev) = events.try_recv() {
        everything.push(format!("{ev:?}"));
    }
    for (i, text) in everything.iter().enumerate() {
        for s in &secrets {
            assert!(!text.contains(s.as_str()), "text {i} holds a secret: {text}");
        }
    }
    let mut files = vec![t.r._dir.path().to_path_buf()];
    while let Some(p) = files.pop() {
        if p.is_dir() {
            files.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        } else {
            let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).to_string();
            assert!(!secrets.iter().any(|s| text.contains(s.as_str())), "{} holds a secret", p.display());
        }
    }
    assert!(t.r.mcp.redact(&format!("x {secret} y")).contains("<redacted"), "the client secret is redacted too");
}
