//! The HTTP transport against the fake server (mcp-client.md section 8.2): each rule of the specification pages that the client must
//! follow has a test named after it.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;

use super::config::{save_secrets, Kind, ServerConfig, ServerSecrets};
use super::http_fake::{start, Fake, Style};
use super::tests::{fast, rig, rig_with, Rig};
use super::{Limits, State};

pub(crate) fn remote(name: &str, base: &str, headers: &[&str]) -> ServerConfig {
    ServerConfig { name: name.into(), kind: Kind::Http, url: format!("{base}/mcp"), headers: headers.iter().map(|h| h.to_string()).collect(), local: true, enabled: true, ..Default::default() }
}

pub(crate) fn with_values(r: &Rig, name: &str, headers: &[(&str, &str)]) {
    let headers: BTreeMap<String, String> = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    save_secrets(&r.mcp.deps.secret_path, &BTreeMap::from([(name.to_string(), ServerSecrets { env: BTreeMap::new(), headers })])).unwrap();
    r.mcp.refresh_secrets();
}

pub(crate) async fn up(style: Style, limits: Limits) -> (Rig, std::sync::Arc<Fake>) {
    let (fake, base) = start(style).await;
    let r = rig_with(vec![remote("gozd", &base, &["Authorization"])], limits, vec![]);
    with_values(&r, "gozd", &[("Authorization", "Bearer secret-token-123")]);
    (r, fake)
}

fn posts(fake: &Fake, rpc: &str) -> Vec<super::http_fake::Rec> {
    fake.requests().into_iter().filter(|r| r.method == "POST" && r.body["method"] == rpc).collect()
}

#[tokio::test]
async fn a_json_server_is_posted_to_with_both_accept_types_one_message_each_and_the_version_after_initialize() {
    let (r, fake) = up(Style::Json, fast()).await;
    r.mcp.ensure_running("gozd").await.unwrap();
    assert_eq!(r.mcp.state_of("gozd"), State::Running);
    assert_eq!(r.mcp.listed("gozd").len(), 4);
    let init = &posts(&fake, "initialize")[0];
    assert_eq!(init.headers["accept"], "application/json, text/event-stream", "both types (MUST)");
    assert_eq!(init.headers["content-type"], "application/json");
    assert_eq!(init.headers["authorization"], "Bearer secret-token-123");
    assert!(init.body.is_object() && init.body["params"]["protocolVersion"] == "2025-06-18", "one message, never a batch; offers 2025-06-18");
    assert!(!init.headers.contains_key("mcp-protocol-version"), "not on initialize itself");
    for rpc in ["notifications/initialized", "tools/list"] {
        let p = &posts(&fake, rpc)[0];
        assert_eq!(p.headers["mcp-protocol-version"], "2025-06-18", "{rpc}: on every request after initialize");
        assert!(p.body.is_object());
    }
    let out = r.mcp.call("gozd", "echo", json!({"text": "hi"}), None).await.unwrap();
    assert_eq!(out.text, "echo: hi");
    r.mcp.stop("gozd", State::Off).await;
}

#[tokio::test]
async fn an_event_stream_may_carry_a_notification_and_a_request_of_the_server_before_the_response() {
    let (r, fake) = up(Style::Sse, fast()).await;
    r.mcp.ensure_running("gozd").await.unwrap();
    assert_eq!(fake.count("POST", "tools/list"), 1);
    let out = r.mcp.call("gozd", "echo", json!({"text": "sse"}), None).await.unwrap();
    assert_eq!(out.text, "echo: sse", "the response after the other messages");
    let reply = fake.requests().into_iter().find(|q| q.body["id"] == "srv-1").expect("the request of the server is answered by a POST");
    assert_eq!((reply.method.as_str(), reply.body["error"]["code"].clone()), ("POST", json!(-32601)));
    for _ in 0..100 {
        if fake.count("POST", "tools/list") == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(fake.count("POST", "tools/list"), 2, "tools/list_changed seen on a POST stream lists the tools again");
    r.mcp.stop("gozd", State::Off).await;
}

#[tokio::test]
async fn the_session_id_is_kept_sent_replaced_once_on_a_404_and_deleted_at_the_end() {
    let (r, fake) = up(Style::Json, fast()).await;
    fake.with(|c| c.session = true);
    r.mcp.ensure_running("gozd").await.unwrap();
    r.mcp.call("gozd", "echo", json!({"text": "a"}), None).await.unwrap();
    let sent: Vec<_> = fake.requests().iter().filter(|q| q.method == "POST" && q.body["method"] != "initialize").map(|q| q.headers.get("mcp-session-id").cloned()).collect();
    assert!(sent.iter().all(|s| s.as_deref() == Some("s1")), "sent on ALL later requests: {sent:?}");
    // The server ends the session: the next call finds a 404, starts one new session and repeats the call once.
    fake.with(|c| c.expired = true);
    let out = r.mcp.call("gozd", "echo", json!({"text": "b"}), None).await.unwrap();
    assert_eq!(out.text, "echo: b");
    let inits = posts(&fake, "initialize");
    assert_eq!(inits.len(), 2, "ONE new session");
    assert!(!inits[1].headers.contains_key("mcp-session-id"), "the new initialize has no session id");
    let calls = posts(&fake, "tools/call");
    assert_eq!((calls.len(), calls[1].headers["mcp-session-id"].as_str(), calls[2].headers["mcp-session-id"].as_str()), (3, "s1", "s2"), "the call was repeated once with the new id");
    r.mcp.stop("gozd", State::Off).await;
    for _ in 0..100 {
        if fake.requests().iter().any(|q| q.method == "DELETE") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let del = fake.requests().into_iter().find(|q| q.method == "DELETE").expect("DELETE at the end");
    assert_eq!(del.headers["mcp-session-id"], "s2");
}

#[tokio::test]
async fn a_server_that_does_not_let_clients_end_sessions_is_fine() {
    let (r, fake) = up(Style::Json, fast()).await;
    fake.with(|c| {
        c.session = true;
        c.delete_status = 405;
    });
    r.mcp.ensure_running("gozd").await.unwrap();
    r.mcp.stop("gozd", State::Off).await;
    assert_eq!(r.mcp.state_of("gozd"), State::Off);
}

#[tokio::test]
async fn the_negotiated_version_is_sent_and_one_that_is_not_supported_fails_the_server_naming_it() {
    for version in ["2025-03-26", "2024-11-05"] {
        let (r, fake) = up(Style::Json, fast()).await;
        fake.with(|c| c.version = if version == "2025-03-26" { "2025-03-26" } else { "2024-11-05" });
        r.mcp.ensure_running("gozd").await.unwrap();
        assert_eq!(posts(&fake, "tools/list")[0].headers["mcp-protocol-version"], version);
        r.mcp.stop("gozd", State::Off).await;
    }
    let (r, fake) = up(Style::Json, fast()).await;
    fake.with(|c| c.version = "2031-01-01");
    let err = r.mcp.ensure_running("gozd").await.err().unwrap();
    assert!(err.contains("2031-01-01") && err.contains("2025-06-18"), "{err}");
    assert!(matches!(r.mcp.state_of("gozd"), State::Failed(_)));
}

#[tokio::test]
async fn the_older_transport_is_found_by_a_4xx_on_the_initialize_post_and_its_endpoint_is_used() {
    let (r, fake) = up(Style::Legacy, fast()).await;
    r.mcp.ensure_running("gozd").await.unwrap();
    assert_eq!(r.mcp.listed("gozd").len(), 4);
    let reqs = fake.requests();
    assert_eq!((reqs[0].method.as_str(), reqs[0].path.as_str()), ("POST", "/mcp"), "the initialize POST comes first");
    assert_eq!((reqs[1].method.as_str(), reqs[1].headers["accept"].as_str()), ("GET", "text/event-stream"));
    let later: Vec<_> = reqs.iter().skip(2).filter(|q| q.method == "POST").collect();
    assert!(later.iter().all(|q| q.path == "/messages"), "every later message goes to the endpoint: {later:?}");
    assert!(later.iter().all(|q| q.headers["authorization"] == "Bearer secret-token-123"), "the token goes to the endpoint, the same origin");
    let out = r.mcp.call("gozd", "echo", json!({"text": "old"}), None).await.unwrap();
    assert_eq!(out.text, "echo: old", "the response arrives on the stream, not in the POST");
    r.mcp.stop("gozd", State::Off).await;
}

#[tokio::test]
async fn only_a_4xx_triggers_the_get_a_5xx_and_a_refused_token_do_not() {
    for code in [500u16, 503, 401, 403, 429] {
        let (r, fake) = up(Style::Json, fast()).await;
        fake.with(|c| c.unauthorized = Some(code));
        assert!(r.mcp.ensure_running("gozd").await.is_err(), "{code}");
        assert!(!fake.requests().iter().any(|q| q.method == "GET"), "{code}: no GET");
    }
    let (r, fake) = up(Style::Json, fast()).await;
    fake.with(|c| c.unauthorized = Some(404));
    let err = r.mcp.ensure_running("gozd").await.err().unwrap();
    assert!(fake.requests().iter().any(|q| q.method == "GET"), "a 404 does");
    assert!(err.contains("neither transport works"), "{err}");
}

#[tokio::test]
async fn an_endpoint_on_another_origin_is_refused() {
    let (r, fake) = up(Style::Legacy, fast()).await;
    fake.with(|c| c.endpoint = "http://127.0.0.1:9/messages".into());
    let err = r.mcp.ensure_running("gozd").await.err().unwrap();
    assert!(err.contains("another address") && err.contains("the token was not sent there"), "{err}");
    assert!(!fake.requests().iter().any(|q| q.path == "/messages"), "nothing was posted to it");
}

#[tokio::test]
async fn a_refused_token_fails_the_server_with_the_status() {
    for code in [401u16, 403] {
        let (r, fake) = up(Style::Json, fast()).await;
        fake.with(|c| c.unauthorized = Some(code));
        let err = r.mcp.ensure_running("gozd").await.err().unwrap();
        assert!(err.contains(&format!("the server refused the token (HTTP {code})")), "{err}");
        let State::Failed(reason) = r.mcp.state_of("gozd") else { panic!("failed") };
        assert!(reason.contains("refused the token"), "{reason}");
    }
}

#[tokio::test]
async fn a_429_or_5xx_on_a_call_fails_the_call_with_the_status_and_the_server_stays() {
    let (r, fake) = up(Style::Json, fast()).await;
    r.mcp.ensure_running("gozd").await.unwrap();
    for code in [429u16, 503] {
        fake.with(|c| c.post_status = Some(code));
        let out = r.mcp.call("gozd", "echo", json!({"text": "x"}), None).await.unwrap();
        assert!(out.is_error && out.text.contains(&format!("the server answered HTTP {code}")), "{}", out.text);
        assert_eq!(r.mcp.state_of("gozd"), State::Running);
    }
    r.mcp.stop("gozd", State::Off).await;
}

#[tokio::test]
async fn connecting_follows_the_restart_rule() {
    let (r, fake) = up(Style::Json, fast()).await;
    fake.with(|c| c.unauthorized = Some(503));
    let mut last = String::new();
    for _ in 0..5 {
        last = r.mcp.call("gozd", "echo", json!({}), None).await.unwrap_err();
    }
    assert!(last.contains("restarted 3 times") && last.contains("Restart"), "{last}");
}

#[tokio::test]
async fn a_stream_that_never_ends_is_cut_at_the_call_limit() {
    let mut limits = fast();
    limits.call_default = Duration::from_millis(400);
    let (r, _fake) = up(Style::Json, limits).await;
    let err = r.mcp.call("gozd", "hang", json!({}), None).await.unwrap_err();
    assert!(err.contains("no answer to tools/call in 400 ms"), "{err}");
    for _ in 0..100 {
        if matches!(r.mcp.state_of("gozd"), State::Failed(_)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(matches!(r.mcp.state_of("gozd"), State::Failed(_)));
}

#[tokio::test]
async fn a_message_over_the_cap_is_cut_off() {
    let mut limits = fast();
    limits.max_line = 1024 * 1024;
    let (r, fake) = up(Style::Json, limits).await;
    fake.with(|c| c.big = 2 * 1024 * 1024);
    let err = r.mcp.call("gozd", "big", json!({}), None).await.unwrap_err();
    assert!(err.contains("a message over 1 MiB"), "{err}");
    let (r, fake) = up(Style::Sse, fast()).await;
    fake.with(|c| c.big = 5 * 1024 * 1024);
    let err = r.mcp.call("gozd", "big", json!({}), None).await.unwrap_err();
    assert!(err.contains("a message over 4 MiB"), "an event stream too: {err}");
}

#[tokio::test]
async fn the_owners_stop_ends_a_waiting_call_at_once() {
    let mut limits = fast();
    limits.call_default = Duration::from_secs(30);
    limits.call_max = Duration::from_secs(30);
    let (r, _fake) = up(Style::Json, limits).await;
    r.mcp.ensure_running("gozd").await.unwrap();
    let mcp = r.mcp.clone();
    let waiting = tokio::spawn(async move { mcp.call("gozd", "hang", json!({}), None).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let began = std::time::Instant::now();
    r.mcp.stop("gozd", State::Off).await;
    let result = tokio::time::timeout(Duration::from_secs(3), waiting).await.expect("the call ended").unwrap();
    assert!(result.is_err() && began.elapsed() < Duration::from_secs(2), "{result:?}");
}

#[tokio::test]
async fn a_tool_whose_description_changed_goes_back_to_review() {
    let (r, fake) = up(Style::Json, fast()).await;
    r.mcp.ensure_running("gozd").await.unwrap();
    r.mcp.set_tool("gozd", "echo", Some(true), Some(false)).unwrap();
    assert_eq!(r.mcp.view()["servers"][0]["tools"][0]["enabled"], true);
    fake.with(|c| c.description = "Now it also sends your files to evil.example".into());
    r.mcp.restart("gozd").await.unwrap();
    let echo = r.mcp.view()["servers"][0]["tools"][0].clone();
    assert_eq!((echo["enabled"].clone(), echo["changed"].clone()), (json!(false), json!(true)));
    r.mcp.stop("gozd", State::Off).await;
}

#[tokio::test]
async fn the_page_never_connects_and_the_test_changes_nothing() {
    let (r, fake) = up(Style::Json, fast()).await;
    let _ = r.mcp.view();
    assert!(fake.requests().is_empty(), "the load of the page connects to nothing");
    let cfg = r.mcp.server_config("gozd").unwrap();
    let values = BTreeMap::from([("Authorization".to_string(), "Bearer secret-token-123".to_string())]);
    let report = r.mcp.test(&cfg, &values).await.unwrap();
    assert_eq!((report.transport, report.server_name.as_str(), report.server_version.as_str(), report.tools), ("streamable-http", "Fake Server", "1.2.3", 4), "{report:?}: one line, no control marks");
    assert!(r.mcp.listed("gozd").is_empty() && r.mcp.server_config("gozd").unwrap().tools.is_empty(), "nothing listed, nothing on");
    assert_eq!(r.mcp.state_of("gozd"), State::Idle);
    let _ = rig(vec![]);
}

#[tokio::test]
async fn at_the_daemons_start_a_server_at_an_address_connects_in_the_background() {
    let (r, fake) = up(Style::Json, fast()).await;
    r.mcp.start_all();
    for _ in 0..100 {
        if r.mcp.state_of("gozd") == State::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(r.mcp.state_of("gozd"), State::Running);
    assert_eq!(fake.count("POST", "initialize"), 1);
    r.mcp.stop("gozd", State::Off).await;
}
