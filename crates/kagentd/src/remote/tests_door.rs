//! The door for the Gateway key (remote.md sections 6.2, 6.3, 6.4 and 13), through a nested router behind the production guard.

use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Extension, Router};
use kagent_core::audit::remote::{current, RemoteOrigin};

use super::tests::{rig, Rig, OLD_PHONE, PHONE};
use super::*;

pub const OWNER: &str = "owner-token-0123456789";
const SESSION: &str = "rs_9f8e7d6c";

/// What a handler sees of who asks: the extension and the task's scope.
async fn who(origin: Option<Extension<RemoteOrigin>>) -> String {
    json!({"origin": origin.map(|Extension(o)| o), "scope": current()}).to_string()
}

async fn echo(body: String) -> String {
    body
}

pub fn app(r: &Rig) -> Router {
    let api = Router::new()
        .route("/state", get(who))
        .route("/sessions/{id}/todo", put(who))
        .route("/sessions", post(who))
        .route("/providers", post(who))
        .route("/voice/start", post(who))
        .route("/settings", put(echo))
        .route("/nobody-decided", get(who).post(who))
        .merge(http::routes(r.remote.clone()))
        .fallback(|| async { (StatusCode::NOT_FOUND, "fallback") });
    let api = crate::server::guard_api(api, (Arc::new(OWNER.to_string()), r.remote.clone()));
    Router::new().merge(gateway::routes(r.remote.clone())).nest("/api", api)
}

/// The Gateway refuses a body that is too large before the daemon is asked: its limits are the ones of the routes.
#[test]
fn the_gateway_and_the_daemon_agree_on_the_size_of_a_body() {
    use kagent_gateway::body::{MOST_BODY, MOST_FILE, MOST_IMAGE, MOST_READ};
    let ours = [2 * 1024 * 1024, crate::api::UPLOAD_BODY_BYTES, crate::api::ARTIFACT_BODY_BYTES, crate::ocr::http::UPLOAD_BODY_BYTES];
    assert_eq!([MOST_BODY, MOST_IMAGE, MOST_FILE, MOST_READ], ours.map(|n| n as u64));
}

pub struct Answer(pub u16, pub Value);

impl Answer {
    pub fn code(&self) -> (u16, &str) {
        (self.0, self.1["error"]["code"].as_str().unwrap_or(""))
    }
}

pub async fn send(r: &Rig, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = app(r);
    let served = tokio::spawn(async move { axum::serve(listener, app).await });
    let mut req = reqwest::Client::new().request(method.parse().unwrap(), format!("{base}{path}")).header("content-type", "application/json").body(body.to_string());
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = req.send().await.unwrap();
    let status = res.status().as_u16();
    let text = res.text().await.unwrap();
    served.abort();
    Answer(status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

pub fn auth(key: &str) -> String {
    format!("Bearer {key}")
}

#[tokio::test]
async fn every_row_of_the_door() {
    let r = rig();
    let key = auth(&r.issue());
    let wrong = auth(&format!("gk_{}", "0".repeat(64)));
    let row = |headers: Vec<(&'static str, String)>| {
        let r = &r;
        async move {
            let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let a = send(r, "GET", "/api/state", &headers, "").await;
            (a.0, a.1["error"]["code"].as_str().unwrap_or("").to_string())
        }
    };
    let k = || ("authorization", key.clone());
    let d = |id: &str| ("x-kagent-device", id.to_string());
    let refused = |status: u16, code: &str| (status, code.to_string());
    assert_eq!(row(vec![k(), d(PHONE)]).await, refused(200, ""));
    assert_eq!(row(vec![("authorization", wrong), d(PHONE)]).await, refused(401, "gateway_key_refused"));
    assert_eq!(row(vec![("authorization", "Bearer gk_".into()), d(PHONE)]).await, refused(401, "gateway_key_refused"));
    assert_eq!(row(vec![k()]).await, refused(403, "unknown_device"));
    assert_eq!(row(vec![k(), d(PHONE), d(PHONE)]).await, refused(403, "unknown_device"), "two headers, the same id too");
    assert_eq!(row(vec![k(), d("d_ffffffff")]).await, refused(403, "unknown_device"));
    assert_eq!(row(vec![k(), d("d_1A2B3C4D")]).await, refused(403, "unknown_device"));
    assert_eq!(row(vec![k(), d(OLD_PHONE)]).await, refused(403, "device_revoked"));
    assert_eq!(row(vec![k(), d(PHONE), ("origin", "http://127.0.0.1:7878".into())]).await, refused(403, "forbidden"));
    r.mode(json!("off"));
    assert_eq!(row(vec![k(), d(PHONE)]).await, refused(403, "remote_off"));
    r.mode(json!("vpn"));
    assert_eq!(row(vec![k(), d(PHONE)]).await, refused(200, ""));
    r.remote.revoke_key().await.unwrap();
    assert_eq!(row(vec![k(), d(PHONE)]).await, refused(401, "gateway_key_refused"));
}

#[tokio::test]
async fn the_origin_is_the_devices_and_only_with_the_key() {
    let r = rig();
    let key = auth(&r.issue());
    let as_phone = [("authorization", key.as_str()), ("x-kagent-device", PHONE), ("x-kagent-remote-session", SESSION)];
    let seen = send(&r, "GET", "/api/state", &as_phone, "").await.1;
    let origin = json!({"device": PHONE, "name": "Pixel", "remoteSession": SESSION});
    assert_eq!(seen, json!({"origin": origin, "scope": origin}));
    for odd in [vec![("x-kagent-remote-session", "rs_x")], vec![], vec![("x-kagent-remote-session", SESSION), ("x-kagent-remote-session", SESSION)]] {
        let headers: Vec<(&str, &str)> = as_phone[..2].iter().copied().chain(odd).collect();
        assert_eq!(send(&r, "GET", "/api/state", &headers, "").await.1["origin"]["remoteSession"], Value::Null);
    }
    let owner = auth(OWNER);
    let window = [("authorization", owner.as_str()), ("x-kagent-device", PHONE), ("x-kagent-remote-session", SESSION)];
    assert_eq!(send(&r, "POST", "/api/providers", &window, "").await.1, json!({"origin": null, "scope": null}), "the owner's token with the headers is the window");
}

#[tokio::test]
async fn a_class_decides_before_the_handler() {
    let r = rig();
    let key = auth(&r.issue());
    let phone = [("authorization", key.as_str()), ("x-kagent-device", PHONE)];
    assert_eq!(send(&r, "POST", "/api/sessions", &phone, "").await.0, 200);
    assert_eq!(send(&r, "POST", "/api/providers", &phone, "").await.code(), (403, "step_up_required"));
    let made_up = [phone[0], phone[1], ("x-kagent-step-up", "made-up")];
    for path in ["/api/sessions", "/api/providers"] {
        assert_eq!(send(&r, "POST", path, &made_up, "").await.code(), (403, "step_up_unknown"), "{path}: checked also where none is needed");
    }
    let refused = send(&r, "POST", "/api/voice/start", &phone, "").await;
    assert_eq!(refused.code(), (403, "machine_only"));
    assert_eq!(refused.1["error"]["message"], "at the machine only: the desktop's own microphone");
    for method in ["GET", "POST", "HEAD"] {
        assert_eq!(send(&r, method, "/api/nobody-decided", &phone, "").await.0, 403, "{method}: a route without a class");
    }
    assert_eq!(send(&r, "GET", "/api/no-such-route", &phone, "").await.code(), (404, "not_found"));
    for (method, headers) in [("POST", &phone[..]), ("DELETE", &phone[..])] {
        assert_eq!(send(&r, method, "/api/remote/key", headers, "").await.code(), (403, "machine_only"));
    }
}

#[tokio::test]
async fn a_settings_patch_is_judged_by_its_keys_and_reaches_the_handler_whole() {
    let r = rig();
    let key = auth(&r.issue());
    let phone = [("authorization", key.as_str()), ("x-kagent-device", PHONE)];
    let put = |body: &'static str| send(&r, "PUT", "/api/settings", &phone, body);
    assert_eq!(put(r#"{"ui": {"theme": "dark"}}"#).await.1, json!({"ui": {"theme": "dark"}}));
    assert_eq!(put(r#"{"remote": {"mode": "off"}}"#).await.code(), (403, "machine_only"));
    assert_eq!(put(r#"{"ui": {"theme": "dark"}, "remote": null}"#).await.code(), (403, "machine_only"));
    assert_eq!(put(r#"{"hooks": []}"#).await.code(), (403, "step_up_required"), "a protected key");
    assert_eq!(put(r#"{"home": null}"#).await.code(), (403, "step_up_required"), "a value above protected ones");
}

#[tokio::test]
async fn the_gateways_own_door_takes_the_key_and_nothing_else() {
    let r = rig();
    let key = auth(&r.issue());
    let owner = auth(OWNER);
    let at = |a: &'static str, headers: Vec<(&'static str, String)>| {
        let r = &r;
        async move {
            let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
            send(r, "POST", a, &headers, "").await.0
        }
    };
    assert_eq!(at("/api/gateway/nothing", vec![("authorization", key.clone())]).await, 404, "let in, and there is no such route");
    assert_eq!(at("/api/gateway/control", vec![("authorization", key.clone())]).await, 405, "let in; it is a GET");
    assert_eq!(at("/api/gateway/control", vec![("authorization", owner)]).await, 401, "the owner's token");
    assert_eq!(at("/api/gateway/control", vec![]).await, 401);
    assert_eq!(at("/api/gateway/control", vec![("authorization", key.clone()), ("origin", "http://x".into())]).await, 403);
    r.mode(json!("off"));
    assert_eq!(at("/api/gateway/control", vec![("authorization", key)]).await, 403);
}

#[tokio::test]
async fn only_the_window_makes_and_ends_the_key() {
    let r = rig();
    let owner = auth(OWNER);
    let origin = format!("http://127.0.0.1:{}", crate::paths::port());
    let window = [("authorization", owner.as_str()), ("origin", origin.as_str())];
    for method in ["POST", "DELETE"] {
        assert_eq!(send(&r, method, "/api/remote/key", &window[..1], "").await.code(), (403, "not_the_window"), "{method}");
    }
    assert!(!r.remote.key.exists() && !r.file("gateway").exists());
    assert_eq!(send(&r, "DELETE", "/api/remote/key", &window, "").await.0, 404, "none to end");
    let made = send(&r, "POST", "/api/remote/key", &window, "").await;
    assert_eq!((made.0, &made.1["key"]["issued"]), (200, &json!(true)));
    assert!(!made.1.to_string().contains("gk_"), "the key is in no answer");
    assert_eq!(send(&r, "DELETE", "/api/remote/key", &window, "").await.1, json!({"stoppedTurns": 0, "stoppedRuns": 0}));
}

#[tokio::test]
async fn the_audit_log_says_who_and_what_and_holds_no_key() {
    let r = rig();
    let secret = r.issue();
    let key = auth(&secret);
    let phone = [("authorization", key.as_str()), ("x-kagent-device", PHONE), ("x-kagent-remote-session", SESSION)];
    send(&r, "GET", "/api/state", &phone, "").await;
    send(&r, "PUT", "/api/sessions/s_1/todo", &phone, "{\"text\": \"PRIVATE-BODY\"}").await;
    send(&r, "POST", "/api/providers", &phone, "").await;
    send(&r, "POST", "/api/voice/start", &phone, "").await;
    send(&r, "GET", "/api/state", &[phone[0], ("x-kagent-device", OLD_PHONE)], "").await;
    send(&r, "GET", "/api/state", &[phone[0], ("x-kagent-device", "PRIVATE-HEADER")], "").await;
    let bad = auth(&format!("gk_{}", "1".repeat(64)));
    for _ in 0..5 {
        send(&r, "GET", "/api/state", &[("authorization", bad.as_str())], "").await;
    }
    let who = json!({"id": PHONE, "name": "Pixel"});
    assert_eq!(
        r.notes(),
        [
            json!({"event": "keyIssued"}),
            json!({"event": "request", "device": who, "remoteSession": SESSION, "method": "PUT", "route": "/api/sessions/:id/todo", "status": 200}),
            json!({"event": "request", "device": who, "remoteSession": SESSION, "method": "POST", "route": "/api/providers", "status": 403}),
            json!({"event": "refused", "device": who, "method": "POST", "route": "/api/voice/start", "code": "machine_only"}),
            json!({"event": "refused", "device": {"id": OLD_PHONE, "name": "Old"}, "route": "/api/state", "code": "device_revoked"}),
            json!({"event": "refused", "device": null, "route": "/api/state", "code": "unknown_device"}),
            json!({"event": "refused", "code": "gateway_key_refused", "count": 1}),
        ],
        "a read writes nothing, a flood of bad keys one line"
    );
    let text = r.audit_text();
    for hidden in [&secret[3..], &crate::capture::keys::hash_of(&secret), "PRIVATE", &"1".repeat(64)] {
        assert!(!text.contains(hidden));
    }
}

#[test]
fn a_flood_of_bad_keys_is_counted_not_written() {
    let r = rig();
    let start = Instant::now();
    for i in 0..100 {
        r.remote.note_quietly("refused", "gateway_key_refused", start + Duration::from_millis(i));
    }
    r.remote.note_quietly("refused", "remote_off", start);
    r.remote.note_quietly("refused", "gateway_key_refused", start + NOTE_EVERY);
    let counts: Vec<Value> = r.notes().iter().map(|n| n["count"].clone()).collect();
    assert_eq!(counts, [json!(1), json!(1), json!(100)]);
}

#[tokio::test]
async fn a_socket_of_a_phone_needs_the_same_door_and_hears_of_the_end() {
    let r = rig();
    let key = r.issue();
    let mut headers = HeaderMap::new();
    assert_eq!(r.remote.authenticate_socket(&headers, "/ws").unwrap(), None, "the machine's own socket has a ticket");
    headers.insert("authorization", auth(&key).parse().unwrap());
    assert_eq!(r.remote.authenticate_socket(&headers, "/ws").unwrap_err().1, "unknown_device");
    headers.insert("x-kagent-device", PHONE.parse().unwrap());
    let cut = r.remote.cut();
    assert_eq!(r.remote.authenticate_socket(&headers, "/ws").unwrap().unwrap().device, PHONE);
    assert!(!cut.has_changed().unwrap());
    r.remote.revoke_key().await.unwrap();
    assert!(cut.has_changed().unwrap());
    assert_eq!(r.remote.authenticate_socket(&headers, "/ws").unwrap_err().1, "gateway_key_refused");
}

/// The addresses of this machine's interfaces are for the window: a phone's view has none, and an agent's token reads no view at all.
#[tokio::test]
async fn only_the_window_is_told_the_addresses() {
    let r = rig();
    let key = auth(&r.issue());
    let owner = auth(OWNER);
    let window = send(&r, "GET", "/api/remote", &[("authorization", &owner)], "").await;
    assert_eq!(window.0, 200);
    assert!(window.1["candidates"].is_array(), "{}", window.1);
    let phone = send(&r, "GET", "/api/remote", &[("authorization", &key), ("x-kagent-device", PHONE)], "").await;
    assert_eq!(phone.0, 200);
    assert!(phone.1["settings"].is_object() && phone.1.get("candidates").is_none(), "{}", phone.1);
    let agent = auth(&format!("kat_{}", "0".repeat(64)));
    let refused = send(&r, "GET", "/api/remote", &[("authorization", &agent)], "").await;
    assert_eq!(refused.0, 401);
    assert!(refused.1.get("candidates").is_none());
}

/// security-checks.md sections 19.8 Y1 and 21.2: a phone reaches neither the decoy paths nor a deep audit or its switch, through the
/// real door.
#[tokio::test]
async fn a_phone_is_refused_the_decoys_and_the_deep_audit_at_the_door() {
    let r = rig();
    let key = auth(&r.issue());
    let sec = crate::seccheck::test_rig::rig();
    let api = crate::server::guard_api(crate::seccheck::http::routes::<()>(sec.sec.clone()), (Arc::new(OWNER.to_string()), r.remote.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move { axum::serve(listener, Router::new().nest("/api", api)).await });
    let client = reqwest::Client::new();
    for (method, last) in [(reqwest::Method::POST, "decoys"), (reqwest::Method::DELETE, "decoys"), (reqwest::Method::POST, "audit"), (reqwest::Method::POST, "cloud-code")] {
        let url = format!("{base}/api/seccheck/targets/t_0a1b2c3d/{last}");
        let res = client.request(method.clone(), url).header("authorization", key.as_str()).header("x-kagent-device", PHONE).send().await.unwrap();
        assert_eq!(res.status().as_u16(), 403, "{method}");
        let body: Value = res.json().await.unwrap();
        assert_eq!((body["error"]["code"].as_str(), body["error"]["message"].as_str()), (Some("machine_only"), Some("at the machine only: security checks are used at the machine only")), "{method}");
    }
    served.abort();
}
