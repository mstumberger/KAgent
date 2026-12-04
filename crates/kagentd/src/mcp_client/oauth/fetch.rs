//! The requests of the sign-in (mcp-client.md section 9.3): through the same `Admit` as the server's own (one lookup, the request to that
//! address), no redirect followed, 20 s, a body of at most 64 KiB, and a JSON answer only when it says it is JSON and is one object.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderMap, ACCEPT, CONTENT_TYPE};
use reqwest::{Method, Url};
use serde_json::{Map, Value};

use super::super::http_wire::Admit;
use super::super::untrusted;

/// The most a sign-in answer may hold.
pub const MAX_BODY: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

pub enum Body {
    None,
    Json(Value),
    Form(Vec<(&'static str, String)>),
}

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// Why a request was not made or failed. `local`: the guard refused a local address the owner did not tick.
#[derive(Debug, Clone, PartialEq)]
pub struct NetError {
    pub text: String,
    pub local: bool,
}

impl NetError {
    fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), local: false }
    }
}

#[derive(Clone)]
pub struct Net {
    pub admit: Arc<dyn Admit>,
}

fn host(url: &Url) -> String {
    untrusted::line(url.host_str().unwrap_or("the server"), 80)
}

impl Net {
    /// One request. `extra` headers go with it; a secret in the form or the body never appears in an error.
    pub async fn send(&self, method: Method, url: &Url, local: bool, extra: &[(&str, &str)], body: Body) -> Result<Answer, NetError> {
        let addresses = self.admit.admit(url, local).await.map_err(|text| NetError { local: text.contains("on my network"), text })?;
        let mut builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(10)).timeout(TIMEOUT).user_agent(concat!("kagent/", env!("CARGO_PKG_VERSION")));
        if let (Some(h), false) = (url.host_str(), addresses.is_empty()) {
            builder = builder.resolve_to_addrs(h, &addresses);
        }
        let http = builder.build().map_err(|_| NetError::new("the HTTP client could not be made"))?;
        let mut rb = http.request(method, url.clone());
        for (name, value) in extra {
            rb = rb.header(*name, *value);
        }
        rb = match body {
            Body::None => rb,
            Body::Json(v) => rb.header(CONTENT_TYPE, "application/json").body(serde_json::to_vec(&v).unwrap_or_default()),
            Body::Form(pairs) => rb.form(&pairs),
        };
        let h = host(url);
        let mut resp = rb.send().await.map_err(|e| NetError::new(if e.is_timeout() { format!("{h} did not answer in time") } else if e.is_connect() { format!("could not connect to {h}") } else { format!("the request to {h} failed") }))?;
        let status = resp.status().as_u16();
        if resp.status().is_redirection() {
            return Err(NetError::new(format!("{h} answered with a redirect, which KAgent does not follow")));
        }
        let headers = resp.headers().clone();
        let mut out: Vec<u8> = Vec::new();
        let read = async {
            while let Some(chunk) = resp.chunk().await.map_err(|_| NetError::new(format!("the answer of {h} broke off")))? {
                out.extend_from_slice(&chunk);
                if out.len() > MAX_BODY {
                    return Err(NetError::new(format!("{h} sent more than 64 KiB")));
                }
            }
            Ok(())
        };
        tokio::time::timeout(TIMEOUT, read).await.map_err(|_| NetError::new(format!("{h} did not answer in time")))??;
        Ok(Answer { status, headers, body: out })
    }

    /// A `GET` that expects JSON.
    pub async fn get_json(&self, url: &Url, local: bool, extra: &[(&str, &str)]) -> Result<Answer, NetError> {
        let mut with: Vec<(&str, &str)> = vec![(ACCEPT.as_str(), "application/json")];
        with.extend_from_slice(extra);
        self.send(Method::GET, url, local, &with, Body::None).await
    }
}

/// The JSON object of an answer: its media type must be `application/json` and its body one object (strict).
pub fn json_object(a: &Answer, what: &str) -> Result<Map<String, Value>, String> {
    let ct = a.headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if ct != "application/json" {
        return Err(format!("the {what} is not JSON (it says \"{}\")", untrusted::line(&ct, 40)));
    }
    match serde_json::from_slice::<Value>(&a.body) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(format!("the {what} is not one JSON object")),
    }
}

/// A string field of a JSON object, one line and not over `max` characters, or `None`.
pub fn text(m: &Map<String, Value>, key: &str, max: usize) -> Option<String> {
    m.get(key).and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)).map(str::to_string)
}

/// A list of short strings (scopes, methods), at most 50 of at most 200 characters; anything else in it is skipped.
pub fn texts(m: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    let list = m.get(key)?.as_array()?;
    Some(list.iter().filter_map(Value::as_str).filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(|c| c.is_control() || c == ' ')).take(50).map(str::to_string).collect())
}
