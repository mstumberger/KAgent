//! A fake MCP server at an address, on loopback, for the tests of the HTTP transport (mcp-client.md section 8.6). It answers in each
//! of the ways a real one may, and records every request it gets (method, path, headers, body).

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::{json, Value};
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq)]
pub struct Rec {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: Value,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    /// One JSON object.
    Json,
    /// An event stream: a notification and a request of the server first, then the response.
    Sse,
    /// The older transport: POST on `/mcp` is 405, GET opens the stream, messages go to `/messages`.
    Legacy,
}

/// How the fake answers ONE GET of the optional stream (the first of the queue; an empty queue answers 405).
#[derive(Clone)]
pub enum Get {
    /// These raw chunks of an event stream, then it stays open.
    Hold(Vec<String>),
    /// The same after a pause in milliseconds.
    Later(u64, Vec<String>),
    /// These raw chunks, then the stream ends.
    End(Vec<String>),
    /// Events of no meaning, without end.
    Junk,
    /// One event whose data is this many characters, then silence.
    Big(usize),
    Redirect(String),
    /// The session is over: 404, and the next initialize gives a new id.
    SessionEnds,
}

pub struct Cfg {
    pub get: VecDeque<Get>,
    pub style: Style,
    pub session: bool,
    /// The session `s1` is over: a request that carries it is 404.
    pub expired: bool,
    pub version: &'static str,
    pub unauthorized: Option<u16>,
    pub redirect_to: Option<String>,
    pub description: String,
    pub big: usize,
    pub endpoint: String,
    pub delete_status: u16,
    pub post_status: Option<u16>,
    /// The message of the JSON-RPC error body that goes with `post_status`.
    pub error_text: String,
    /// Sent with a `401` (the sign-in, mcp-client.md section 9).
    pub www_authenticate: Option<String>,
    /// `GET /.well-known/oauth-protected-resource...`: this JSON (else 404).
    pub prm: Option<Value>,
    /// `GET /.well-known/oauth-authorization-server...` on the server's own origin: this JSON (else 404).
    pub as_meta: Option<Value>,
    /// Only a request with `Authorization: Bearer <one of these>` is served; others get `401` (shared with the fake sign-in server).
    pub accept: Option<Arc<Mutex<Vec<String>>>>,
    /// Every request is `403`.
    pub forbidden: bool,
}

pub struct Fake {
    pub cfg: Mutex<Cfg>,
    pub rec: Mutex<Vec<Rec>>,
    legacy: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// Streams of GET that are open now.
    pub open: Arc<AtomicUsize>,
}

impl Fake {
    pub fn requests(&self) -> Vec<Rec> {
        self.rec.lock().unwrap().clone()
    }
    pub fn with(&self, f: impl FnOnce(&mut Cfg)) {
        f(&mut self.cfg.lock().unwrap());
    }
    pub fn count(&self, method: &str, rpc: &str) -> usize {
        self.requests().iter().filter(|r| r.method == method && r.body.get("method").and_then(Value::as_str) == Some(rpc)).count()
    }
}

/// Start it; the address is `http://127.0.0.1:<port>`.
pub async fn start(style: Style) -> (Arc<Fake>, String) {
    let cfg = Cfg { get: VecDeque::new(), style, session: false, expired: false, version: "2025-06-18", unauthorized: None, redirect_to: None, description: "Echoes the text.".into(), big: 0, endpoint: "/messages?s=1".into(), delete_status: 200, post_status: None, error_text: String::new(), www_authenticate: None, prm: None, as_meta: None, accept: None, forbidden: false };
    let fake = Arc::new(Fake { cfg: Mutex::new(cfg), rec: Mutex::new(Vec::new()), legacy: Mutex::new(None), open: Arc::new(AtomicUsize::new(0)) });
    let app = Router::new().fallback(handle).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, base)
}

fn tools(description: &str) -> Value {
    json!([
        {"name": "echo", "description": description, "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}, "annotations": {"readOnlyHint": true}},
        {"name": "drop", "description": "Deletes a thing.", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": false, "destructiveHint": true}},
        {"name": "big", "description": "A big answer.", "inputSchema": {"type": "object"}},
        {"name": "hang", "description": "Never ends.", "inputSchema": {"type": "object"}},
    ])
}

fn answer(cfg: &Cfg, msg: &Value) -> Value {
    let id = msg["id"].clone();
    let result = match msg["method"].as_str().unwrap_or("") {
        "initialize" => json!({"protocolVersion": cfg.version, "capabilities": {"tools": {}}, "serverInfo": {"name": "Fake\u{202e} Server", "version": "1.2.3"}}),
        "tools/list" => json!({"tools": tools(&cfg.description)}),
        "tools/call" => match msg["params"]["name"].as_str().unwrap_or("") {
            "big" => json!({"content": [{"type": "text", "text": "x".repeat(cfg.big)}]}),
            _ => json!({"content": [{"type": "text", "text": format!("echo: {}", msg["params"]["arguments"]["text"].as_str().unwrap_or(""))}]}),
        },
        _ => return json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}}),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn sse(events: Vec<String>) -> Response {
    let body = Body::from_stream(futures::stream::iter(events.into_iter().map(|e| Ok::<_, Infallible>(Bytes::from(e)))));
    ([("content-type", "text/event-stream")], body).into_response()
}

fn never_ending() -> Response {
    let stream = futures::stream::unfold(0u64, |n| async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        Some((Ok::<_, Infallible>(Bytes::from_static(b": keepalive\n\n")), n + 1))
    });
    ([("content-type", "text/event-stream")], Body::from_stream(stream)).into_response()
}

async fn handle(State(f): State<Arc<Fake>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let header_map: BTreeMap<String, String> = headers.iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("?").to_string())).collect();
    let msg: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    f.rec.lock().unwrap().push(Rec { method: method.to_string(), path: uri.path().to_string(), headers: header_map.clone(), body: msg.clone() });
    let (style, session, expired, unauthorized, redirect, post_status, delete_status, error_text) = {
        let c = f.cfg.lock().unwrap();
        (c.style, c.session, c.expired, c.unauthorized, c.redirect_to.clone(), c.post_status, c.delete_status, c.error_text.clone())
    };
    if let Some(r) = sign_in(&f, uri.path(), &header_map) {
        return r;
    }
    if let Some(code) = unauthorized {
        return StatusCode::from_u16(code).unwrap().into_response();
    }
    if let Some(to) = redirect {
        return (StatusCode::TEMPORARY_REDIRECT, [("location", to)]).into_response();
    }
    if method == Method::DELETE {
        return StatusCode::from_u16(delete_status).unwrap().into_response();
    }
    if style == Style::Legacy {
        return legacy(&f, &method, uri.path(), &msg);
    }
    if method == Method::GET {
        return get(&f, &header_map);
    }
    if let Some(code) = post_status.filter(|_| msg["method"] != "initialize") {
        return (StatusCode::from_u16(code).unwrap(), [("content-type", "application/json")], json!({"jsonrpc": "2.0", "error": {"code": -32000, "message": error_text}}).to_string()).into_response();
    }
    let rpc = msg["method"].as_str().unwrap_or("");
    let sent_session = header_map.get("mcp-session-id").map(String::as_str);
    if session && rpc != "initialize" && sent_session.is_some_and(|s| s == "s1") && expired {
        return StatusCode::NOT_FOUND.into_response();
    }
    if session && rpc != "initialize" && sent_session.is_none() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if msg.get("id").is_none() || rpc.is_empty() {
        return StatusCode::ACCEPTED.into_response();
    }
    let reply = answer(&f.cfg.lock().unwrap(), &msg);
    let mut resp = if rpc == "tools/call" && msg["params"]["name"] == "hang" {
        never_ending()
    } else if style == Style::Sse {
        let method = if rpc == "tools/call" { "notifications/tools/list_changed" } else { "notifications/message" };
        let note = json!({"jsonrpc": "2.0", "method": method, "params": {}});
        let ask = json!({"jsonrpc": "2.0", "id": "srv-1", "method": "roots/list"});
        sse(vec![format!("data: {note}\n\n"), format!("id: 2\nevent: message\ndata: {ask}\n\n"), format!("event: message\ndata: {reply}\n\n")])
    } else {
        ([("content-type", "application/json")], reply.to_string()).into_response()
    };
    if rpc == "initialize" && session {
        let sid = if expired { "s2" } else { "s1" };
        resp.headers_mut().insert("mcp-session-id", sid.parse().unwrap());
    }
    resp
}

/// The sign-in parts: the two metadata documents, and the token check of a server that wants one.
fn sign_in(f: &Fake, path: &str, headers: &BTreeMap<String, String>) -> Option<Response> {
    let c = f.cfg.lock().unwrap();
    let json_of = |v: &Option<Value>| match v {
        Some(v) => ([("content-type", "application/json")], v.to_string()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    };
    if path.starts_with("/.well-known/oauth-protected-resource") {
        return Some(json_of(&c.prm));
    }
    if path.starts_with("/.well-known/oauth-authorization-server") {
        return Some(json_of(&c.as_meta));
    }
    if c.forbidden {
        return Some(StatusCode::FORBIDDEN.into_response());
    }
    let refused = match &c.accept {
        Some(list) => !headers.get("authorization").and_then(|a| a.strip_prefix("Bearer ")).is_some_and(|t| list.lock().unwrap().iter().any(|x| x == t)),
        None => c.unauthorized == Some(401) && c.www_authenticate.is_some(),
    };
    if !refused {
        return None;
    }
    let mut r = StatusCode::UNAUTHORIZED.into_response();
    if let Some(w) = &c.www_authenticate {
        r.headers_mut().insert("www-authenticate", w.parse().unwrap());
    }
    Some(r)
}

/// Counts an open stream while its body lives.
struct Open(Arc<AtomicUsize>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn held(f: &Fake, wait: u64, chunks: Vec<String>, end: bool) -> Response {
    f.open.fetch_add(1, Ordering::SeqCst);
    let guard = Open(f.open.clone());
    let stream = futures::stream::unfold((chunks.into_iter(), guard, false), move |(mut it, guard, done)| async move {
        if wait > 0 && !done {
            tokio::time::sleep(Duration::from_millis(wait)).await;
        }
        match it.next() {
            Some(c) => Some((Ok::<_, Infallible>(Bytes::from(c)), (it, guard, true))),
            None if end => None,
            None => futures::future::pending().await,
        }
    });
    ([("content-type", "text/event-stream")], Body::from_stream(stream)).into_response()
}

/// The optional stream: the next scripted answer, 405 when there is none.
fn get(f: &Arc<Fake>, headers: &BTreeMap<String, String>) -> Response {
    let script = {
        let mut c = f.cfg.lock().unwrap();
        if c.session && c.expired && headers.get("mcp-session-id").is_some_and(|s| s == "s1") {
            return StatusCode::NOT_FOUND.into_response();
        }
        c.get.pop_front()
    };
    match script {
        None => StatusCode::METHOD_NOT_ALLOWED.into_response(),
        Some(Get::Hold(chunks)) => held(f, 0, chunks, false),
        Some(Get::Later(ms, chunks)) => held(f, ms, chunks, false),
        Some(Get::End(chunks)) => held(f, 0, chunks, true),
        Some(Get::Redirect(to)) => (StatusCode::TEMPORARY_REDIRECT, [("location", to)]).into_response(),
        Some(Get::SessionEnds) => {
            f.cfg.lock().unwrap().expired = true;
            StatusCode::NOT_FOUND.into_response()
        }
        Some(Get::Big(n)) => held(f, 0, vec![format!("data: {}\n\n", "x".repeat(n))], false),
        Some(Get::Junk) => {
            f.open.fetch_add(1, Ordering::SeqCst);
            let guard = Open(f.open.clone());
            let chunk = "event: junk\ndata: x\n\n".repeat(50);
            let stream = futures::stream::unfold(guard, move |guard| {
                let chunk = chunk.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                    Some((Ok::<_, Infallible>(Bytes::from(chunk)), guard))
                }
            });
            ([("content-type", "text/event-stream")], Body::from_stream(stream)).into_response()
        }
    }
}

fn legacy(f: &Arc<Fake>, method: &Method, path: &str, msg: &Value) -> Response {
    if path == "/messages" && *method == Method::POST {
        let tx = f.legacy.lock().unwrap().clone();
        if msg.get("id").is_some() {
            let reply = answer(&f.cfg.lock().unwrap(), msg);
            if let Some(tx) = tx {
                let _ = tx.send(format!("event: message\ndata: {reply}\n\n"));
            }
        }
        return StatusCode::ACCEPTED.into_response();
    }
    if *method == Method::GET {
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let endpoint = f.cfg.lock().unwrap().endpoint.clone();
        let _ = tx.send(format!("event: endpoint\ndata: {endpoint}\n\n"));
        *f.legacy.lock().unwrap() = Some(tx);
        let stream = futures::stream::poll_fn(move |cx| rx.poll_recv(cx).map(|o| o.map(|s| Ok::<_, Infallible>(Bytes::from(s)))));
        return ([("content-type", "text/event-stream")], Body::from_stream(stream)).into_response();
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}
