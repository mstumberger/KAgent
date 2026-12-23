//! A fake Hub on loopback for the tests (no network): API answers, files with `Range`, redirects, and
//! the faults a download meets (a stream that breaks, a server that ignores `Range`, a slow one).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub range: Option<String>,
    pub authorization: Option<String>,
    pub query: String,
}

#[derive(Default)]
struct State_ {
    json: Mutex<HashMap<String, (u16, Value)>>,
    text: Mutex<HashMap<String, (String, String)>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    redirects: Mutex<HashMap<String, String>>,
    links: Mutex<HashMap<String, String>>,
    headers: Mutex<HashMap<String, Vec<(String, String)>>>,
    status: Mutex<HashMap<String, u16>>,
    /// The next file answer breaks after this many bytes.
    cut: Mutex<Option<usize>>,
    ignore_range: AtomicBool,
    slow: AtomicBool,
    /// File answers sent without a `Content-Length` (chunked).
    no_length: AtomicBool,
    seen: Mutex<Vec<Seen>>,
    file_requests: AtomicUsize,
}

pub struct FakeHub {
    pub addr: SocketAddr,
    st: Arc<State_>,
}

impl FakeHub {
    pub async fn start() -> Self {
        let st = Arc::new(State_::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().fallback(serve).with_state(st.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { addr, st }
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// `GET <path>` answers this JSON with this status.
    pub fn json(&self, path: &str, status: u16, v: Value) {
        self.st.json.lock().unwrap().insert(path.into(), (status, v));
    }

    pub fn text(&self, path: &str, content_type: &str, body: &str) {
        self.st.text.lock().unwrap().insert(path.into(), (content_type.into(), body.into()));
    }

    pub fn file(&self, path: &str, bytes: Vec<u8>) {
        self.st.files.lock().unwrap().insert(path.into(), bytes);
    }

    /// The `Link` header an API path answers with (the next page of a search).
    pub fn link(&self, path: &str, value: &str) {
        self.st.links.lock().unwrap().insert(path.into(), value.into());
    }

    /// A header an API path answers with (a rate limit's `x-ratelimit-*`).
    pub fn header(&self, path: &str, name: &str, value: &str) {
        self.st.headers.lock().unwrap().entry(path.into()).or_default().push((name.into(), value.into()));
    }

    pub fn redirect(&self, path: &str, to: &str) {
        self.st.redirects.lock().unwrap().insert(path.into(), to.into());
    }

    pub fn status(&self, path: &str, code: u16) {
        self.st.status.lock().unwrap().insert(path.into(), code);
    }

    pub fn break_next_after(&self, bytes: usize) {
        *self.st.cut.lock().unwrap() = Some(bytes);
    }

    pub fn ignore_range(&self, on: bool) {
        self.st.ignore_range.store(on, Ordering::SeqCst);
    }

    /// File answers without a `Content-Length` (a server that streams).
    pub fn no_length(&self, on: bool) {
        self.st.no_length.store(on, Ordering::SeqCst);
    }

    pub fn slow(&self, on: bool) {
        self.st.slow.store(on, Ordering::SeqCst);
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.st.seen.lock().unwrap().clone()
    }

    /// How many times a file (not an API path) was asked for.
    pub fn file_requests(&self) -> usize {
        self.st.file_requests.load(Ordering::SeqCst)
    }
}

async fn serve(State(st): State<Arc<State_>>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    let header = |n: &str| req.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
    let (range, authorization) = (header("range"), header("authorization"));
    st.seen.lock().unwrap().push(Seen { path: path.clone(), range: range.clone(), authorization, query: req.uri().query().unwrap_or_default().to_string() });
    if let Some(code) = st.status.lock().unwrap().get(&path).copied() {
        return StatusCode::from_u16(code).unwrap().into_response();
    }
    if let Some(to) = st.redirects.lock().unwrap().get(&path).cloned() {
        let mut r = StatusCode::FOUND.into_response();
        r.headers_mut().insert("location", HeaderValue::from_str(&to).unwrap());
        return r;
    }
    if let Some((status, v)) = st.json.lock().unwrap().get(&path).cloned() {
        let mut r = (StatusCode::from_u16(status).unwrap(), v.to_string()).into_response();
        r.headers_mut().insert("content-type", HeaderValue::from_static("application/json"));
        if let Some(l) = st.links.lock().unwrap().get(&path) {
            r.headers_mut().insert("link", HeaderValue::from_str(l).unwrap());
        }
        for (n, v) in st.headers.lock().unwrap().get(&path).into_iter().flatten() {
            r.headers_mut().insert(axum::http::HeaderName::from_bytes(n.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        return r;
    }
    if let Some((ct, body)) = st.text.lock().unwrap().get(&path).cloned() {
        let mut r = body.into_response();
        r.headers_mut().insert("content-type", HeaderValue::from_str(&ct).unwrap());
        return r;
    }
    let Some(all) = st.files.lock().unwrap().get(&path).cloned() else { return StatusCode::NOT_FOUND.into_response() };
    st.file_requests.fetch_add(1, Ordering::SeqCst);
    let from = range.as_deref().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.strip_suffix('-')).and_then(|n| n.parse::<usize>().ok()).filter(|_| !st.ignore_range.load(Ordering::SeqCst));
    if from.is_some_and(|f| f >= all.len()) {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    }
    let start = from.unwrap_or(0);
    let body = all[start..].to_vec();
    let total = all.len();
    let cut = st.cut.lock().unwrap().take();
    let slow = st.slow.load(Ordering::SeqCst);
    let mut chunks: Vec<Result<Vec<u8>, std::io::Error>> = Vec::new();
    match cut {
        Some(n) => {
            chunks.push(Ok(body[..n.min(body.len())].to_vec()));
            chunks.push(Err(std::io::Error::other("the connection broke")));
        }
        None => chunks.extend(body.chunks(64 * 1024).map(|c| Ok(c.to_vec()))),
    }
    let stream = futures::stream::unfold(chunks.into_iter(), move |mut it| async move {
        let next = it.next()?;
        if slow {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Some((next, it))
    });
    let mut r = Response::new(Body::from_stream(stream));
    if from.is_some() {
        *r.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    let h = r.headers_mut();
    if !st.no_length.load(Ordering::SeqCst) {
        h.insert("content-length", HeaderValue::from(body.len()));
    }
    h.insert("content-type", HeaderValue::from_static("application/octet-stream"));
    if from.is_some() {
        h.insert("content-range", HeaderValue::from_str(&format!("bytes {start}-{}/{total}", total - 1)).unwrap());
    }
    r
}
