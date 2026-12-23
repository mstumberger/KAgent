//! A fake llama.cpp router for the tests: one loopback server that answers what the real router was observed to answer
//! (plans/facts-llama-router-observed.md): `/health` without a key, `GET /models` with a status per model, `POST /models/load` (404 for
//! an unknown model, the model is `loading` for a while, then `loaded`), `POST /models/unload?wait=1` (400 `model is not running`), and a
//! chat request that blocks while its model loads. Every request is logged with the key it carried. Nothing is ever loaded for real.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

#[derive(Default)]
pub struct Inner {
    pub models: BTreeMap<String, String>,
    pub load_time: Duration,
    /// `(method and path, the bearer key or "")` of each request.
    pub seen: Vec<(String, String)>,
    /// When set, a load and a chat request wait here for a permit (`FakeRouter::release`) before they answer.
    pub hold: Option<Arc<tokio::sync::Semaphore>>,
    /// Every unload answers a 500 (a router that cannot stop the model).
    pub fail_unload: bool,
    /// The body of every chat request, in order.
    pub bodies: Vec<Value>,
    /// What a chat request answers (default "hello").
    pub reply: Option<String>,
    /// Every chat request answers 400 with this message (a router that refuses).
    pub fail_chat: Option<String>,
    /// These models fail to load: their row becomes `unloaded` with `failed: true` and exit code 1 (a file the router cannot run).
    pub fail_load: Vec<String>,
}

#[derive(Clone)]
pub struct FakeRouter {
    pub base: String,
    pub inner: Arc<Mutex<Inner>>,
}

type St = Arc<Mutex<Inner>>;

fn key_of(h: &HeaderMap) -> String {
    h.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("").to_string()
}

fn note(st: &St, what: &str, h: &HeaderMap) {
    st.lock().unwrap().seen.push((what.to_string(), key_of(h)));
}

/// A held request waits for its permit.
async fn wait_held(st: &St) {
    let hold = st.lock().unwrap().hold.clone();
    if let Some(h) = hold {
        h.acquire().await.unwrap().forget();
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": {"code": status.as_u16(), "message": message, "type": "invalid_request_error"}}))).into_response()
}

/// The model becomes `loading`, and `loaded` after the load time; false when it is unknown.
fn begin_load(st: &St, model: &str) -> Option<Duration> {
    let mut g = st.lock().unwrap();
    let wait = g.load_time;
    let fails = g.fail_load.iter().any(|m| m == model);
    let status = g.models.get_mut(model)?;
    if fails {
        *status = "failed".into();
        return Some(Duration::ZERO);
    }
    if status == "loaded" {
        return Some(Duration::ZERO);
    }
    *status = "loading".into();
    Some(wait)
}

fn end_load(st: &St, model: &str) {
    if let Some(s) = st.lock().unwrap().models.get_mut(model).filter(|s| *s != "failed") {
        *s = "loaded".into();
    }
}

async fn health() -> Response {
    Json(json!({"status": "ok"})).into_response()
}

async fn list_models(State(st): State<St>, h: HeaderMap) -> Response {
    note(&st, "GET /models", &h);
    let data: Vec<Value> = st.lock().unwrap().models.iter().map(|(id, s)| if s == "failed" { json!({"id": id, "status": {"value": "unloaded", "failed": true, "exit_code": 1}}) } else { json!({"id": id, "status": {"value": s}}) }).collect();
    Json(json!({"data": data, "object": "list"})).into_response()
}

async fn load(State(st): State<St>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    note(&st, "POST /models/load", &h);
    wait_held(&st).await;
    let model = b["model"].as_str().unwrap_or_default().to_string();
    let Some(wait) = begin_load(&st, &model) else { return error(StatusCode::NOT_FOUND, "model not found") };
    let st2 = st.clone();
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        end_load(&st2, &model);
    });
    Json(json!({"success": true})).into_response()
}

async fn unload(State(st): State<St>, h: HeaderMap, Query(q): Query<BTreeMap<String, String>>, Json(b): Json<Value>) -> Response {
    note(&st, &format!("POST /models/unload wait={}", q.get("wait").map_or("", String::as_str)), &h);
    let model = b["model"].as_str().unwrap_or_default();
    let mut g = st.lock().unwrap();
    if g.fail_unload {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "proxy error: Could not establish connection");
    }
    match g.models.get_mut(model) {
        Some(s) if s == "loaded" || s == "sleeping" => {
            *s = "unloaded".into();
            Json(json!({"success": true})).into_response()
        }
        _ => error(StatusCode::BAD_REQUEST, "model is not running"),
    }
}

async fn v1_models(State(st): State<St>, h: HeaderMap) -> Response {
    note(&st, "GET /v1/models", &h);
    let data: Vec<Value> = st.lock().unwrap().models.keys().map(|id| json!({"id": id, "object": "model"})).collect();
    Json(json!({"data": data, "object": "list"})).into_response()
}

async fn embeddings(State(st): State<St>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    note(&st, "POST /v1/embeddings", &h);
    let n = b["input"].as_array().map_or(1, Vec::len);
    let data: Vec<Value> = (0..n).map(|i| json!({"index": i, "embedding": [0.5, 0.25]})).collect();
    Json(json!({"data": data})).into_response()
}

async fn chat(State(st): State<St>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    note(&st, "POST /v1/chat/completions", &h);
    st.lock().unwrap().bodies.push(b.clone());
    wait_held(&st).await;
    if let Some(m) = st.lock().unwrap().fail_chat.clone() {
        return error(StatusCode::BAD_REQUEST, &m);
    }
    let model = b["model"].as_str().unwrap_or_default().to_string();
    let Some(wait) = begin_load(&st, &model) else { return error(StatusCode::BAD_REQUEST, &format!("model '{model}' not found")) };
    tokio::time::sleep(wait).await;
    end_load(&st, &model);
    let reply = st.lock().unwrap().reply.clone().unwrap_or_else(|| "hello".into());
    if b["stream"] == true {
        let body = format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"delta": {"content": reply}}]}));
        return ([("content-type", "text/event-stream")], body).into_response();
    }
    Json(json!({"choices": [{"message": {"role": "assistant", "content": reply}}], "timings": {"predicted_per_second": 42.25}})).into_response()
}

impl FakeRouter {
    pub async fn start(models: &[&str], load_time: Duration) -> Self {
        let inner = Arc::new(Mutex::new(Inner { models: models.iter().map(|m| (m.to_string(), "unloaded".to_string())).collect(), load_time, seen: Vec::new(), hold: None, fail_unload: false, bodies: Vec::new(), reply: None, fail_chat: None, fail_load: Vec::new() }));
        let app = Router::new().route("/health", get(health)).route("/models", get(list_models)).route("/models/load", post(load)).route("/models/unload", post(unload)).route("/v1/chat/completions", post(chat)).route("/v1/models", get(v1_models)).route("/v1/embeddings", post(embeddings)).with_state(inner.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { base, inner }
    }

    pub fn status(&self, model: &str) -> Option<String> {
        self.inner.lock().unwrap().models.get(model).cloned()
    }

    /// From now on a load and a chat request wait until `release`.
    pub fn hold(&self) {
        self.inner.lock().unwrap().hold = Some(Arc::new(tokio::sync::Semaphore::new(0)));
    }

    /// One held request (or the next one) goes on.
    pub fn release(&self) {
        if let Some(h) = &self.inner.lock().unwrap().hold {
            h.add_permits(1);
        }
    }

    /// From now on a chat request answers `text`.
    pub fn reply(&self, text: &str) {
        self.inner.lock().unwrap().reply = Some(text.to_string());
    }

    /// From now on a chat request is refused with `message`.
    pub fn fail_chat(&self, message: &str) {
        self.inner.lock().unwrap().fail_chat = Some(message.to_string());
    }

    /// From now on `model` fails to load.
    pub fn fail_load(&self, model: &str) {
        self.inner.lock().unwrap().fail_load.push(model.to_string());
    }

    pub fn bodies(&self) -> Vec<Value> {
        self.inner.lock().unwrap().bodies.clone()
    }

    pub fn seen(&self) -> Vec<(String, String)> {
        self.inner.lock().unwrap().seen.clone()
    }
}
