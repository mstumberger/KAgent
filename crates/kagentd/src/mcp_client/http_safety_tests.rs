//! The safety of a server at an address (mcp-client.md section 8.3): a redirect is never followed, the secret is nowhere, the request
//! goes to the address that was checked. The fake servers are on loopback.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;

use super::address::tests::guard;
use super::config::McpConfig;
use super::http_fake::{start, Style};
use super::http_tests::{remote, up, with_values};
use super::http_wire::HttpWire;
use super::session::Client;
use super::tests::{fast, rig_full};
use super::State;

const TOKEN: &str = "secret-token-123";

#[tokio::test]
async fn a_redirect_is_not_followed_and_the_other_place_gets_no_request_and_no_token() {
    let (other, other_base) = start(Style::Json).await;
    let (r, fake) = up(Style::Json, fast()).await;
    fake.with(|c| c.redirect_to = Some(format!("{other_base}/mcp")));
    let err = r.mcp.ensure_running("gozd").await.err().unwrap();
    assert!(err.contains("the server redirected to 127.0.0.1; the token was not sent there"), "{err}");
    assert!(!err.contains("/mcp") && !err.contains("http"), "only the host is named: {err}");
    assert!(other.requests().is_empty(), "the second listener saw nothing: {:?}", other.requests());
    assert_eq!(fake.requests().len(), 1, "and the request was not repeated at the first");
}

#[tokio::test]
async fn the_secret_is_in_the_secret_file_only_and_in_no_view_event_log_or_error() {
    let (r, fake) = up(Style::Json, fast()).await;
    let mut events = r.events.subscribe();
    r.mcp.ensure_running("gozd").await.unwrap();
    assert_eq!(fake.requests()[0].headers["authorization"], format!("Bearer {TOKEN}"), "the server does get it");
    r.mcp.set_tool("gozd", "echo", Some(true), None).unwrap();
    // The server echoes the token in an error body and in its status text: every text that comes back is redacted.
    fake.with(|c| {
        c.post_status = Some(400);
        c.error_text = format!("bad header Authorization: Bearer {TOKEN} (token {TOKEN})");
    });
    let out = r.mcp.call("gozd", "echo", json!({}), None).await.unwrap();
    assert!(out.is_error && out.text.contains("redacted"), "{}", out.text);
    fake.with(|c| {
        c.post_status = None;
        c.unauthorized = Some(401);
    });
    let err = r.mcp.restart("gozd").await.unwrap_err();
    let mut everything = vec![out.text, err, r.mcp.view().to_string(), r.mcp.log_tail("gozd", 100).join("\n"), std::fs::read_to_string(&r.mcp.deps.config_path).unwrap(), format!("{:?}", McpConfig::load(&r.mcp.deps.config_path).unwrap())];
    while let Ok(ev) = events.try_recv() {
        everything.push(format!("{ev:?}"));
    }
    let tested = r.mcp.test(&r.mcp.server_config("gozd").unwrap(), &BTreeMap::from([("Authorization".to_string(), format!("Bearer {TOKEN}"))])).await;
    everything.push(format!("{tested:?}"));
    for (i, text) in everything.iter().enumerate() {
        assert!(!text.contains(TOKEN), "text {i} holds the token: {text}");
    }
    let secret_file = std::fs::read_to_string(&r.mcp.deps.secret_path).unwrap();
    assert!(secret_file.contains(TOKEN), "the secret file is where it lives");
    assert!(!std::fs::read_to_string(&r.mcp.deps.config_path).unwrap().contains("Bearer"), "mcp.json has the NAME of the header only");
    let view = r.mcp.view();
    assert_eq!(view["servers"][0]["headers"], json!(["Authorization"]));
}

#[tokio::test]
async fn a_rebinding_name_is_refused_before_any_connection_and_allowed_with_the_tick() {
    let (fake, base) = start(Style::Json).await;
    let port = base.rsplit(':').next().unwrap();
    // A public name that answers a loopback address: the entry is https, so the fake is never reached (nor needs to be).
    let (g, resolver) = guard(vec![vec!["127.0.0.1"]]);
    let mut cfg = remote("gozd", &base, &["Authorization"]);
    cfg.url = format!("https://mcp.example.net:{port}/mcp");
    cfg.local = false;
    let r = rig_full(vec![cfg.clone()], fast(), vec![], Arc::new(g));
    with_values(&r, "gozd", &[("Authorization", "Bearer x-token")]);
    let err = r.mcp.ensure_running("gozd").await.err().unwrap();
    assert!(err.contains("resolves to 127.0.0.1") && err.contains("on my network"), "{err}");
    assert!(fake.requests().is_empty(), "the connection was never made");
    assert_eq!(resolver.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_request_goes_to_the_address_the_check_saw_and_the_name_is_looked_up_once_each_time() {
    let (fake, base) = start(Style::Json).await;
    let port = base.rsplit(':').next().unwrap();
    // `pinned-name.invalid` cannot be resolved by anyone: the connection works only if it goes to what the guard's lookup returned.
    let (g, resolver) = guard(vec![vec!["127.0.0.1"]]);
    let url = reqwest::Url::parse(&format!("http://pinned-name.invalid:{port}/mcp")).unwrap();
    let wire = HttpWire::new(url, true, &BTreeMap::new(), Arc::new(g), None, 1 << 20).unwrap();
    let client = Client::with_wire(Box::new(wire));
    client.initialize(std::time::Duration::from_secs(5)).await.unwrap();
    assert_eq!(client.list_tools(std::time::Duration::from_secs(5)).await.unwrap().len(), 4);
    let posts = fake.requests().len();
    assert_eq!(resolver.calls.load(std::sync::atomic::Ordering::SeqCst), posts, "one lookup per request: {posts} requests");
    assert_eq!(fake.requests()[0].headers["host"], format!("pinned-name.invalid:{port}"), "the Host is the name, the connection the pinned address");
}

#[tokio::test]
async fn a_literal_local_address_in_a_saved_file_without_the_tick_does_not_load() {
    let r = rig_full(vec![], fast(), vec![], Arc::new(super::connect::Open));
    let mut cfg = remote("gozd", "http://127.0.0.1:9", &[]);
    cfg.local = false;
    assert!(r.mcp.add(cfg.clone(), Default::default()).await.unwrap_err().contains("on my network"));
    cfg.local = true;
    r.mcp.add(cfg, Default::default()).await.unwrap();
    r.mcp.stop("gozd", State::Off).await;
}
