//! The REST client of Home Assistant (home-assistant.md section 4). Every URL is the configured origin plus a fixed path; an entity id is
//! checked before it goes into a URL or a body; a redirect is never followed; an answer is read up to `BODY_CAP`; the token is held only
//! in the header value and removed from every error text.

use std::time::Duration;

use reqwest::{Method, StatusCode, Url};
use serde_json::Value;

/// An answer is read up to this many bytes.
pub const BODY_CAP: usize = 8 << 20;
const CONNECT: Duration = Duration::from_secs(5);
const WHOLE: Duration = Duration::from_secs(15);
/// What of an error text of Home Assistant is kept.
const ERROR_TEXT: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HaError {
    /// No address, or no token for it.
    NotConfigured(&'static str),
    Refused,
    Forbidden,
    NotFound,
    Redirect,
    Unavailable(String),
    Server(u16),
    Rejected(u16, String),
    Malformed(&'static str),
    TooLarge,
    /// Refused by KAgent before any request (a bad entity id).
    Invalid(String),
}

impl std::fmt::Display for HaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured(what) => write!(f, "Home Assistant is not connected: {what}"),
            Self::Refused => write!(f, "Home Assistant refused the token (401): set a new long-lived access token in Settings -> Home Assistant"),
            Self::Forbidden => write!(f, "Home Assistant says this user may not do that (403)"),
            Self::NotFound => write!(f, "Home Assistant has no such entity (404)"),
            Self::Redirect => write!(f, "the address redirects; set the final address in Settings -> Home Assistant"),
            Self::Unavailable(why) => write!(f, "cannot reach Home Assistant: {why}"),
            Self::Server(code) => write!(f, "Home Assistant failed (status {code})"),
            Self::Rejected(code, text) if text.is_empty() => write!(f, "Home Assistant refused the request (status {code})"),
            Self::Rejected(code, text) => write!(f, "Home Assistant refused the request (status {code}): {text}"),
            Self::Malformed(what) => write!(f, "Home Assistant answered with something unreadable: {what}"),
            Self::TooLarge => write!(f, "the answer of Home Assistant is larger than {} MiB", BODY_CAP >> 20),
            Self::Invalid(why) => write!(f, "{why}"),
        }
    }
}

/// The documented shape of an entity id: `<domain>.<object_id>`, lowercase letters, digits and `_`, at most 255 characters.
pub fn entity_ok(id: &str) -> bool {
    let Some((domain, object)) = id.split_once('.') else { return false };
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    id.len() <= 255 && part(domain) && part(object)
}

/// `text` without the token (anywhere, in any case of its own), one line, cleaned and cut.
pub fn scrub(text: &str, token: &str) -> String {
    let mut t = text.to_string();
    if token.len() >= 4 {
        t = t.replace(token, "[token]");
    }
    crate::net::guard::clean::line(&t, ERROR_TEXT)
}

pub struct Client {
    base: Url,
    token: String,
    http: reqwest::Client,
}

impl Client {
    /// `origin` has passed `settings::check_url`.
    pub fn new(origin: Url, token: &str) -> Result<Self, HaError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT)
            .timeout(WHOLE)
            .user_agent(concat!("kagent/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| HaError::Unavailable("no http client".into()))?;
        let mut base = origin;
        base.set_path("/");
        base.set_query(None);
        base.set_fragment(None);
        Ok(Self { base, token: token.to_string(), http })
    }

    fn url(&self, path: &str) -> Url {
        let mut u = self.base.clone();
        u.set_path(path);
        u
    }

    async fn send(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value, HaError> {
        let mut req = self.http.request(method, self.url(path)).bearer_auth(&self.token).header("Accept", "application/json");
        if let Some(b) = body {
            req = req.json(b);
        }
        let mut resp = req.send().await.map_err(|e| HaError::Unavailable(scrub(&reason(&e), &self.token)))?;
        let status = resp.status();
        if status.is_redirection() {
            return Err(HaError::Redirect);
        }
        let bytes = read_capped(&mut resp).await.map_err(|e| match e {
            HaError::Unavailable(why) => HaError::Unavailable(scrub(&why, &self.token)),
            other => other,
        })?;
        match status {
            StatusCode::UNAUTHORIZED => return Err(HaError::Refused),
            StatusCode::FORBIDDEN => return Err(HaError::Forbidden),
            StatusCode::NOT_FOUND => return Err(HaError::NotFound),
            s if s.is_server_error() => return Err(HaError::Server(s.as_u16())),
            s if !s.is_success() => return Err(HaError::Rejected(s.as_u16(), scrub(&String::from_utf8_lossy(&bytes), &self.token))),
            _ => {}
        }
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| HaError::Malformed("not JSON"))
    }

    /// `GET /api/`: the API is up and the token is taken.
    pub async fn check(&self) -> Result<Value, HaError> {
        self.send(Method::GET, "/api/", None).await
    }

    /// `GET /api/config`.
    pub async fn config(&self) -> Result<Value, HaError> {
        self.send(Method::GET, "/api/config", None).await
    }

    /// `GET /api/states`: a list of state objects; anything else is unreadable.
    pub async fn states(&self) -> Result<Vec<Value>, HaError> {
        match self.send(Method::GET, "/api/states", None).await? {
            Value::Array(list) => Ok(list),
            _ => Err(HaError::Malformed("the states are not a list")),
        }
    }

    /// `GET /api/states/<entity_id>`; `None` for an unknown entity (404).
    pub async fn state(&self, entity_id: &str) -> Result<Option<Value>, HaError> {
        if !entity_ok(entity_id) {
            return Err(HaError::Invalid(format!("'{}' is not an entity id (domain.object_id, lowercase)", crate::net::guard::clean::line(entity_id, 80))));
        }
        match self.send(Method::GET, &format!("/api/states/{entity_id}"), None).await {
            Ok(v) if v.is_object() => Ok(Some(v)),
            Ok(_) => Err(HaError::Malformed("the state is not an object")),
            Err(HaError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `GET /api/services`: its shape is not documented; only Test reads it.
    pub async fn services(&self) -> Result<Value, HaError> {
        self.send(Method::GET, "/api/services", None).await
    }

    /// `POST /api/services/<domain>/<service>` with `{"entity_id": <id>, ...data}`. The domain and service come from the fixed table
    /// (`table.rs`) only; the entity id is checked here again.
    pub(super) async fn call(&self, domain: &str, service: &str, entity_id: &str, data: &serde_json::Map<String, Value>) -> Result<Value, HaError> {
        if !entity_ok(entity_id) || !entity_id.starts_with(&format!("{domain}.")) {
            return Err(HaError::Invalid(format!("'{}' is not an entity of {domain}", crate::net::guard::clean::line(entity_id, 80))));
        }
        let mut body = serde_json::Map::new();
        body.insert("entity_id".into(), Value::String(entity_id.into()));
        for (k, v) in data {
            body.insert(k.clone(), v.clone());
        }
        self.send(Method::POST, &format!("/api/services/{domain}/{service}"), Some(&Value::Object(body))).await
    }
}

/// Why a request failed, without its URL (the address is the owner's, not a secret, but it is not needed either).
fn reason(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "no answer in time".into();
    }
    if e.is_connect() {
        return "the connection was refused or the host is not reachable".into();
    }
    let mut text = e.to_string();
    if let Some(url) = e.url() {
        text = text.replace(url.as_str(), "");
    }
    text
}

/// The body, at most `BODY_CAP` bytes: a longer one is an error, read no further.
async fn read_capped(resp: &mut reqwest::Response) -> Result<Vec<u8>, HaError> {
    if resp.content_length().is_some_and(|n| n as usize > BODY_CAP) {
        return Err(HaError::TooLarge);
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| HaError::Unavailable(reason(&e)))? {
        if out.len() + chunk.len() > BODY_CAP {
            return Err(HaError::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}
