//! The HTTP client of `/api/agent/*`. A failure to reach the daemon is an answer too (status 0, an envelope with `unreachable`).

use std::time::Duration;

use serde_json::{json, Value};

/// The port of the daemon: 7878, or `KAGENT_PORT` for an instance under `KAGENT_HOME` (the daemon's own rule).
pub fn port() -> u16 {
    if std::env::var_os("KAGENT_HOME").is_some() {
        if let Some(p) = std::env::var("KAGENT_PORT").ok().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p >= 1024) {
            return p;
        }
    }
    7878
}

/// What the daemon answered: its HTTP status (0 when there was no answer) and the envelope.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

impl Reply {
    pub fn unreachable(why: impl Into<String>) -> Self {
        Self { status: 0, body: json!({"apiVersion": 1, "ok": false, "error": {"code": "unreachable", "message": why.into()}}) }
    }
}

pub struct Client {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(token: String) -> Self {
        Self::at(format!("http://127.0.0.1:{}", port()), token)
    }

    pub fn at(base: String, token: String) -> Self {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(120)).build().expect("an HTTP client");
        Self { base, token, http }
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Reply {
        match req.bearer_auth(&self.token).send().await {
            Ok(res) => {
                let status = res.status().as_u16();
                let body = res.json::<Value>().await.unwrap_or_else(|_| json!({"apiVersion": 1, "ok": false, "error": {"code": "bad_answer", "message": "the daemon's answer is not JSON"}}));
                Reply { status, body }
            }
            Err(e) => Reply::unreachable(format!("KAgent does not answer on {}: {}. Is the daemon running?", self.base, if e.is_connect() { "connection refused".to_string() } else { e.to_string() })),
        }
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.send(self.http.get(format!("{}{path}", self.base))).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Reply {
        self.send(self.http.post(format!("{}{path}", self.base)).json(body)).await
    }

    pub async fn put(&self, path: &str, body: &Value) -> Reply {
        self.send(self.http.put(format!("{}{path}", self.base)).json(body)).await
    }

    /// A `204` has no body: it is an answer of `ok`.
    pub async fn delete(&self, path: &str) -> Reply {
        match self.http.delete(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await {
            Ok(res) if res.status().as_u16() == 204 => Reply { status: 204, body: json!({"ok": true}) },
            Ok(res) => {
                let status = res.status().as_u16();
                Reply { status, body: res.json::<Value>().await.unwrap_or_else(|_| json!({"ok": false, "error": {"code": "bad_answer", "message": "the daemon's answer is not JSON"}})) }
            }
            Err(e) => Reply::unreachable(format!("KAgent does not answer on {}: {}. Is the daemon running?", self.base, if e.is_connect() { "connection refused".to_string() } else { e.to_string() })),
        }
    }
}
