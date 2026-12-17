//! A fake RouterOS REST router for tests (docs/specs/network-guard.md section 19, S-32): axum on 127.0.0.1 on an ephemeral port,
//! plain HTTP, every request recorded. The fixtures are from documentation, not recorded, and use documentation ranges only.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: String,
}

#[derive(Default)]
pub struct FakeState {
    pub requests: Vec<Req>,
    /// The address-list entries the fake holds.
    pub lists: Vec<Value>,
    /// The entries of `/ipv6/firewall/address-list`.
    pub lists6: Vec<Value>,
    /// Answer every PUT of an IPv6 entry with this status and body.
    pub fail_put6: Option<(u16, Value)>,
    /// Apply the IPv6 PUT, then answer with this status anyway.
    pub apply_then_fail6: Option<u16>,
    /// Answer every GET of the IPv6 list with 500 (a lookup that fails).
    pub fail_get6: bool,
    /// Answer every DELETE in the IPv6 list with 500.
    pub fail_delete6: bool,
    /// Answer every DELETE in the IPv4 list with 500.
    pub fail_delete: bool,
    pub fixtures: HashMap<String, Value>,
    /// Answer a GET of this path with 200 and this text instead of JSON.
    pub raw: HashMap<String, String>,
    /// Answer every PUT with this status and body (a router error).
    pub fail_put: Option<(u16, Value)>,
    /// Apply the PUT, then answer with this status anyway (a timeout or an error after the change).
    pub apply_then_fail: Option<u16>,
    /// Wait this many milliseconds before answering a GET of this path (a router that is slow).
    pub delay_ms: HashMap<String, u64>,
    /// Answer an address-list GET with every entry, ignoring the query.
    pub ignore_query: bool,
    /// Answer an address-list GET with what the list held when it arrived, but only after this many milliseconds (a slow answer).
    pub late_ms: u64,
    /// The sniffer's settings (`/tool/sniffer`), with `running`.
    pub sniffer: Value,
    /// Answer this many stop requests with 500 before one works.
    pub fail_stop: u32,
    /// The start answers 500: `Some(true)` after it started the sniffer anyway, `Some(false)` without starting it.
    pub fail_start: Option<bool>,
    /// The sniffer's set answers 500: `Some(true)` after it applied the fields anyway, `Some(false)` without applying them.
    pub fail_set: Option<bool>,
    /// The `detail` of the sniffer's 500 answers (the router's own text: hostile in a test).
    pub error_detail: String,
    next_id: u32,
}

/// From documentation, not recorded: the sniffer's settings with the names of the MikroTik manual, stopped, nothing streamed.
pub fn idle_sniffer() -> Value {
    json!({"running": "false", "streaming-enabled": "false", "streaming-server": "0.0.0.0", "filter-port": "", "filter-ip-address": "", "filter-stream": "false", "memory-limit": "100KiB"})
}

pub struct Fake {
    pub addr: SocketAddr,
    pub state: Arc<Mutex<FakeState>>,
}

impl Fake {
    pub fn requests(&self) -> Vec<Req> {
        self.state.lock().unwrap().requests.clone()
    }
    pub fn writes(&self) -> Vec<Req> {
        self.requests().into_iter().filter(|r| r.method != "GET").collect()
    }
    pub fn add_entry6(&self, list: &str, address: &str, comment: &str) -> String {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        let id = format!("*{:X}", 0x100 + s.next_id);
        s.lists6.push(json!({".id": id, "list": list, "address": address, "timeout": "59m", "comment": comment, "dynamic": "true"}));
        id
    }
    pub fn add_entry(&self, list: &str, address: &str, comment: &str) -> String {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        let id = format!("*{:X}", 0x100 + s.next_id);
        s.lists.push(json!({".id": id, "list": list, "address": address, "timeout": "59m", "comment": comment, "dynamic": "true"}));
        id
    }
}

/// From documentation, not recorded: the shapes of the REST API's answers for these menus, with documentation addresses.
fn fixtures() -> HashMap<String, Value> {
    HashMap::from([
        ("/ip/address".to_string(), json!([{".id": "*1", "address": "192.0.2.1/24", "interface": "bridge"}, {".id": "*2", "address": "198.51.100.20/24", "interface": "ether1"}])),
        ("/ip/route".to_string(), json!([{".id": "*3", "dst-address": "0.0.0.0/0", "gateway": "198.51.100.1", "immediate-gw": "198.51.100.1%ether1"}, {".id": "*4", "dst-address": "192.0.2.0/24", "gateway": "bridge"}])),
        ("/ip/dns".to_string(), json!({"servers": "203.0.113.53", "dynamic-servers": "203.0.113.54", "allow-remote-requests": "true"})),
        ("/ip/dns/cache".to_string(), json!([])),
        ("/ip/firewall/raw".to_string(), json!([])),
        ("/ip/firewall/filter".to_string(), json!([])),
        ("/ipv6/firewall/filter".to_string(), json!([])),
        ("/ip/arp".to_string(), json!([])),
        ("/ip/dhcp-server/lease".to_string(), json!([])),
        ("/log".to_string(), json!([])),
    ])
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (decode(k), decode(v))).collect()
}

async fn handle(State(st): State<Arc<Mutex<FakeState>>>, method: Method, uri: Uri, _headers: HeaderMap, body: String) -> Response {
    let path = uri.path().strip_prefix("/rest").unwrap_or(uri.path()).to_string();
    let q = uri.query().unwrap_or("").to_string();
    let delay = st.lock().unwrap().delay_ms.get(&path).copied();
    if let Some(ms) = delay {
        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
    }
    if method == Method::GET && path == "/ip/firewall/address-list" {
        // The list as it is when the request arrives; `late_ms` delays only the answer.
        let (rows, late) = {
            let mut s = st.lock().unwrap();
            s.requests.push(Req { method: method.to_string(), path: path.clone(), query: q.clone(), body: body.clone() });
            let want = if s.ignore_query { vec![] } else { query(&q) };
            let rows: Vec<Value> = s.lists.iter().filter(|e| want.iter().all(|(k, v)| e.get(k).and_then(Value::as_str) == Some(v.as_str()))).cloned().collect();
            (rows, s.late_ms)
        };
        if late > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(late)).await;
        }
        return Json(Value::Array(rows)).into_response();
    }
    let mut s = st.lock().unwrap();
    s.requests.push(Req { method: method.to_string(), path: path.clone(), query: q.clone(), body: body.clone() });
    if path == "/ipv6/firewall/address-list" || path.starts_with("/ipv6/firewall/address-list/") {
        return ipv6_list(&mut s, method.as_str(), &path, &q, &body);
    }
    match (method.as_str(), path.as_str()) {
        ("PUT", "/ip/firewall/address-list") => {
            if let Some((code, b)) = s.fail_put.clone() {
                return (StatusCode::from_u16(code).unwrap(), Json(b)).into_response();
            }
            let mut v: Value = serde_json::from_str(&body).unwrap_or(json!({}));
            // From documentation, not recorded: /ip/firewall/address-list is IPv4 only.
            if v.get("address").and_then(Value::as_str).is_some_and(|a| a.contains(':')) {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": 400, "message": "Bad Request", "detail": "invalid value for argument address"}))).into_response();
            }
            s.next_id += 1;
            v[".id"] = json!(format!("*{:X}", 0x100 + s.next_id));
            s.lists.push(v.clone());
            if let Some(code) = s.apply_then_fail {
                return (StatusCode::from_u16(code).unwrap(), Json(json!({"error": code, "message": "Internal Server Error"}))).into_response();
            }
            Json(v).into_response()
        }
        ("DELETE", p) if p.starts_with("/ip/firewall/address-list/") && s.fail_delete => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": 500, "message": "Internal Server Error"}))).into_response(),
        ("DELETE", p) if p.starts_with("/ip/firewall/address-list/") => {
            let id = decode(&p["/ip/firewall/address-list/".len()..]);
            let before = s.lists.len();
            s.lists.retain(|e| e.get(".id").and_then(Value::as_str) != Some(id.as_str()));
            if s.lists.len() == before {
                return (StatusCode::NOT_FOUND, Json(json!({"error": 404, "message": "Not Found"}))).into_response();
            }
            StatusCode::NO_CONTENT.into_response()
        }
        ("GET", "/tool/sniffer") => Json(s.sniffer.clone()).into_response(),
        ("POST", "/tool/sniffer/set") => {
            let fail = s.fail_set;
            if fail != Some(false) {
                let v: Value = serde_json::from_str(&body).unwrap_or(json!({}));
                for (k, val) in v.as_object().into_iter().flatten() {
                    s.sniffer[k] = val.clone();
                }
            }
            if fail.is_some() {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": 500, "message": "Internal Server Error", "detail": s.error_detail}))).into_response();
            }
            Json(json!([])).into_response()
        }
        ("POST", "/tool/sniffer/start") => match s.fail_start {
            Some(applied) => {
                if applied {
                    s.sniffer["running"] = json!("true");
                }
                (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": 500, "message": "Internal Server Error"}))).into_response()
            }
            None => {
                s.sniffer["running"] = json!("true");
                Json(json!([])).into_response()
            }
        },
        ("POST", "/tool/sniffer/stop") => {
            if s.fail_stop > 0 {
                s.fail_stop -= 1;
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": 500, "message": "Internal Server Error", "detail": s.error_detail}))).into_response();
            }
            s.sniffer["running"] = json!("false");
            Json(json!([])).into_response()
        }
        ("GET", p) if s.raw.contains_key(p) => s.raw[p].clone().into_response(),
        ("GET", p) => match s.fixtures.get(p) {
            Some(v) => Json(v.clone()).into_response(),
            None => (StatusCode::NOT_FOUND, Json(json!({"error": 404, "message": "Not Found"}))).into_response(),
        },
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": 400, "message": "Bad Request"}))).into_response(),
    }
}

/// From documentation, not recorded: `/ipv6/firewall/address-list` answers as the IPv4 menu does, and takes IPv6 addresses only.
fn ipv6_list(s: &mut FakeState, method: &str, path: &str, q: &str, body: &str) -> Response {
    match method {
        "GET" if s.fail_get6 => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": 500, "message": "Internal Server Error"}))).into_response(),
        "DELETE" if s.fail_delete6 => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": 500, "message": "Internal Server Error"}))).into_response(),
        "GET" => {
            let want = query(q);
            Json(Value::Array(s.lists6.iter().filter(|e| want.iter().all(|(k, v)| e.get(k).and_then(Value::as_str) == Some(v.as_str()))).cloned().collect())).into_response()
        }
        "PUT" => {
            if let Some((code, b)) = s.fail_put6.clone() {
                return (StatusCode::from_u16(code).unwrap(), Json(b)).into_response();
            }
            let mut v: Value = serde_json::from_str(body).unwrap_or(json!({}));
            if !v.get("address").and_then(Value::as_str).is_some_and(|a| a.contains(':')) {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": 400, "message": "Bad Request", "detail": "invalid value for argument address"}))).into_response();
            }
            s.next_id += 1;
            v[".id"] = json!(format!("*{:X}", 0x100 + s.next_id));
            s.lists6.push(v.clone());
            if let Some(code) = s.apply_then_fail6 {
                return (StatusCode::from_u16(code).unwrap(), Json(json!({"error": code, "message": "Internal Server Error"}))).into_response();
            }
            Json(v).into_response()
        }
        "DELETE" => {
            let id = decode(path.rsplit('/').next().unwrap_or(""));
            let before = s.lists6.len();
            s.lists6.retain(|e| e.get(".id").and_then(Value::as_str) != Some(id.as_str()));
            if s.lists6.len() == before {
                return (StatusCode::NOT_FOUND, Json(json!({"error": 404, "message": "Not Found"}))).into_response();
            }
            StatusCode::NO_CONTENT.into_response()
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": 400, "message": "Bad Request"}))).into_response(),
    }
}

pub async fn start() -> Fake {
    let state = Arc::new(Mutex::new(FakeState { fixtures: fixtures(), sniffer: idle_sniffer(), ..Default::default() }));
    let app = axum::Router::new().fallback(handle).with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Fake { addr, state }
}
