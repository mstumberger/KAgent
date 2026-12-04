//! The wire of a server at an address (mcp-client.md section 8.2): Streamable HTTP, and the older HTTP+SSE transport when the server
//! turns out to speak it. The rules are those read from the specification pages on 2026-11-30 (`plans/mcp-http-facts.md`).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, Response, Url};
use serde_json::{json, Value};
use tokio::sync::Mutex as AsyncMutex;

use super::session::{Client, Stream};
use super::sse_pump::{message_of, pump, Sink, SseReader};
use super::untrusted;
use super::wire::{SendError, Wire};

/// The version KAgent offers, and the ones it accepts in the answer.
pub const OFFER: &str = "2025-06-18";
pub const ACCEPTED: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Where a request may go: the rules about the address and the addresses to connect to (empty: as the URL says).
#[async_trait]
pub trait Admit: Send + Sync {
    async fn admit(&self, url: &Url, local: bool) -> Result<Vec<SocketAddr>, String>;
}

/// The access token of a signed-in server (mcp-client.md section 9.8). Its errors are the fault's reason (a sign-in is marked).
#[async_trait]
pub trait Bearer: Send + Sync {
    /// The token to send now (renewed first when it is about to expire).
    async fn token(&self) -> Result<String, String>;
    /// The server answered `401` to `used`: a renewed token (or the one another request renewed meanwhile).
    async fn renew(&self, used: &str) -> Result<String, String>;
    /// The server refused the renewed token too: the reason (the sign-in is over).
    async fn rejected(&self) -> String;
}

#[derive(Clone, Default, PartialEq)]
pub(super) enum Mode {
    /// Before the answer to `initialize`: a 4xx may mean the older transport.
    #[default]
    Detecting,
    Streamable,
    /// The older transport: every message is POSTed to this address.
    Legacy(Url),
}

#[derive(Default)]
pub(super) struct St {
    pub(super) mode: Mode,
    pub(super) session: Option<String>,
    pub(super) version: Option<String>,
    pub(super) init: Option<Value>,
}

pub struct HttpWire {
    pub(super) url: Url,
    headers: HeaderMap,
    /// The owner's "this server is on my network".
    local: bool,
    admit: Arc<dyn Admit>,
    /// A signed-in server's token source; it goes to the server's own origin only.
    bearer: Option<Arc<dyn Bearer>>,
    pub(super) max: usize,
    pub(super) st: Mutex<St>,
    reinit: AsyncMutex<()>,
    ids: AtomicU64,
}

/// A token that could not be had: a sign-in that is over cuts the connection (marked), anything else fails this one request.
fn token_error(reason: String) -> SendError {
    if super::oauth::sign_in_reason(&reason).is_some() {
        SendError::Fault(reason)
    } else {
        SendError::Failed(reason)
    }
}

/// `application/json` -> false, `text/event-stream` -> true.
pub(super) fn media(resp: &Response) -> Result<bool, SendError> {
    let ct = resp.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match ct.as_str() {
        "application/json" => Ok(false),
        "text/event-stream" => Ok(true),
        other => Err(SendError::Failed(format!("the server answered with \"{}\" instead of JSON or an event stream", untrusted::line(other, 40)))),
    }
}

impl HttpWire {
    /// The values are marked sensitive; a name or value that cannot be a header is an error sentence (without the value).
    pub fn new(url: Url, local: bool, values: &BTreeMap<String, String>, admit: Arc<dyn Admit>, bearer: Option<Arc<dyn Bearer>>, max: usize) -> Result<Self, String> {
        let mut headers = HeaderMap::new();
        for (name, value) in values {
            let n = HeaderName::from_bytes(name.as_bytes()).map_err(|_| format!("'{name}' is not a header name"))?;
            let mut v = HeaderValue::from_str(value).map_err(|_| format!("the value of the header {name} cannot be sent"))?;
            v.set_sensitive(true);
            headers.insert(n, v);
        }
        Ok(Self { url, headers, local, admit, bearer, max, st: Mutex::new(St::default()), reinit: AsyncMutex::new(()), ids: AtomicU64::new(1 << 40) })
    }

    pub(super) fn snapshot(&self) -> (Mode, Option<String>, Option<String>) {
        let st = self.st.lock().unwrap();
        (st.mode.clone(), st.session.clone(), st.version.clone())
    }

    /// One client for one request: the host is looked up once, here, and the connection goes to that address. No redirect is followed.
    async fn http(&self, url: &Url) -> Result<reqwest::Client, SendError> {
        let addresses = self.admit.admit(url, self.local).await.map_err(SendError::Fault)?;
        let mut builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(10)).user_agent(concat!("kagent/", env!("CARGO_PKG_VERSION")));
        if let (Some(host), false) = (url.host_str(), addresses.is_empty()) {
            builder = builder.resolve_to_addrs(host, &addresses);
        }
        builder.build().map_err(|_| SendError::Fault("the HTTP client could not be made".into()))
    }

    /// One request. `resume` is the `Last-Event-ID` of a GET that resumes a stream. A signed-in server's token goes on it, and a `401`
    /// renews the token once and repeats the request once (section 9.8).
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn call(&self, method: Method, url: &Url, sid: Option<&str>, version: Option<&str>, body: Option<&Value>, stream: bool, resume: Option<&str>) -> Result<Response, SendError> {
        let mut token = match &self.bearer {
            Some(b) => Some(b.token().await.map_err(token_error)?),
            None => None,
        };
        let mut renewed = false;
        loop {
            let resp = self.call_once(method.clone(), url, sid, version, body, stream, resume, token.as_deref()).await?;
            match (resp.status().as_u16(), &self.bearer, token.as_deref()) {
                (401, Some(b), Some(used)) if !renewed => {
                    renewed = true;
                    token = Some(b.renew(used).await.map_err(token_error)?);
                }
                (401, Some(b), _) => return Err(SendError::Fault(b.rejected().await)),
                // A server without a header of the owner's asks for a sign-in (section 9.2).
                (401, None, _) if self.headers.is_empty() => return Err(SendError::Fault(super::oauth::mark("the server asks you to sign in"))),
                (403, Some(_), _) => return Err(SendError::Fault("the server refused: missing permission (HTTP 403)".into())),
                (code @ (401 | 403), None, _) => return Err(SendError::Fault(format!("the server refused the token (HTTP {code})"))),
                _ => return Ok(resp),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn call_once(&self, method: Method, url: &Url, sid: Option<&str>, version: Option<&str>, body: Option<&Value>, stream: bool, resume: Option<&str>, token: Option<&str>) -> Result<Response, SendError> {
        let http = self.http(url).await?;
        let mut rb = http.request(method, url.clone()).headers(self.headers.clone());
        if let Some(t) = token {
            // The token goes to the server's own origin and nowhere else, whoever asked for the request.
            if url.origin() != self.url.origin() {
                return Err(SendError::Fault(format!("a request to {} was refused: the token goes to the server's own address only", untrusted::line(url.host_str().unwrap_or("?"), 80))));
            }
            let mut v = HeaderValue::from_str(&format!("Bearer {t}")).map_err(|_| SendError::Fault("the sign-in token cannot be sent in a header: sign in again".into()))?;
            v.set_sensitive(true);
            rb = rb.header(AUTHORIZATION, v);
        }
        rb = match (body, stream) {
            (Some(_), _) => rb.header(ACCEPT, "application/json, text/event-stream").header(CONTENT_TYPE, "application/json"),
            (None, true) => rb.header(ACCEPT, "text/event-stream"),
            (None, false) => rb,
        };
        if let Some(sid) = sid {
            rb = rb.header("Mcp-Session-Id", sid);
        }
        if let Some(v) = version {
            rb = rb.header("MCP-Protocol-Version", v);
        }
        if let Some(id) = resume {
            rb = rb.header("Last-Event-ID", id);
        }
        if let Some(body) = body {
            rb = rb.body(serde_json::to_vec(body).unwrap_or_default());
        }
        let host = untrusted::line(url.host_str().unwrap_or("the server"), 80);
        let resp = rb.send().await.map_err(|e| {
            SendError::Fault(if e.is_timeout() { format!("{host} did not answer in time") } else if e.is_connect() { format!("could not connect to {host}") } else { format!("the request to {host} failed") })
        })?;
        let status = resp.status();
        if status.is_redirection() {
            let to = resp.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).and_then(|l| url.join(l).ok()).and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "another address".into());
            return Err(SendError::Fault(format!("the server redirected to {}; the token was not sent there", untrusted::line(&to, 80))));
        }
        Ok(resp)
    }

    async fn post(&self, url: &Url, msg: &Value, sid: Option<&str>, version: Option<&str>) -> Result<Response, SendError> {
        self.call(Method::POST, url, sid, version, Some(msg), false, None).await
    }

    /// An answer that is not a success: its status, and the message of a JSON-RPC error body when there is one (untrusted text).
    pub(super) async fn status_error(status: u16, mut resp: Response) -> SendError {
        let mut body: Vec<u8> = Vec::new();
        while body.len() < 4096 {
            match resp.chunk().await {
                Ok(Some(c)) => body.extend_from_slice(&c),
                _ => break,
            }
        }
        let said = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(|m| untrusted::line(m, 160)));
        SendError::Failed(match said {
            Some(m) => format!("the server answered HTTP {status}: {m}"),
            None => format!("the server answered HTTP {status}"),
        })
    }

    fn accept_session(&self, resp: &Response) -> Result<(), SendError> {
        if let Some(v) = resp.headers().get("mcp-session-id") {
            let ok = v.as_bytes().iter().all(|b| (0x21..=0x7e).contains(b)) && !v.is_empty() && v.len() <= 512;
            if !ok {
                return Err(SendError::Fault("the server sent a session id with characters that are not allowed".into()));
            }
            self.st.lock().unwrap().session = Some(v.to_str().unwrap_or_default().to_string());
        }
        Ok(())
    }

    fn spawn_pump(&self, client: &Arc<Client>, resp: Response, sse: bool, id: Option<u64>) {
        let (client, max) = (client.clone(), self.max);
        tokio::spawn(async move {
            if let Err(reason) = pump(resp, sse, id, max, Sink::Client(&client)).await {
                return client.fail(reason);
            }
            if let Some(id) = id {
                client.answer_missing(id, "the server's answer ended without a response");
            }
        });
    }

    /// A 404 for a request that carried the session id: ONE new session (initialize and `initialized`, without the id).
    pub(super) async fn new_session(&self, old: &str) -> Result<(), SendError> {
        let _one = self.reinit.lock().await;
        let init = {
            let mut st = self.st.lock().unwrap();
            if st.session.as_deref() != Some(old) {
                return Ok(());
            }
            st.session = None;
            st.version = None;
            st.init.clone()
        };
        let mut init = init.ok_or_else(|| SendError::Failed("the session ended and there is nothing to start another with".into()))?;
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        init["id"] = json!(id);
        let resp = self.post(&self.url, &init, None, None).await?;
        if !resp.status().is_success() {
            return Err(Self::status_error(resp.status().as_u16(), resp).await);
        }
        let sse = media(&resp)?;
        self.accept_session(&resp)?;
        let mut got: Vec<Value> = Vec::new();
        pump(resp, sse, Some(id), self.max, Sink::Collect(&mut got)).await.map_err(SendError::Fault)?;
        let result = got.iter().find(|v| v.get("id").and_then(Value::as_u64) == Some(id)).and_then(|v| v.get("result")).ok_or_else(|| SendError::Failed("the server did not start a new session".into()))?;
        self.negotiated(result).map_err(SendError::Fault)?;
        let (_, sid, version) = self.snapshot();
        let ready = self.post(&self.url, &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}), sid.as_deref(), version.as_deref()).await?;
        if !ready.status().is_success() {
            return Err(Self::status_error(ready.status().as_u16(), ready).await);
        }
        Ok(())
    }

    /// The POST of `initialize` was answered 4xx: ask for the stream of the older transport and read its `endpoint` event.
    async fn go_legacy(&self, client: &Arc<Client>, init: &Value, posted: u16) -> Result<(), SendError> {
        let neither = |got: String| SendError::Fault(format!("neither transport works: HTTP {posted} to the POST, {got} to the GET"));
        let resp = self.call(Method::GET, &self.url, None, None, None, true, None).await?;
        if !resp.status().is_success() {
            return Err(neither(format!("HTTP {}", resp.status().as_u16())));
        }
        if !media(&resp).unwrap_or(false) {
            return Err(neither("an answer that is not an event stream".into()));
        }
        let mut reader = SseReader::new(resp, self.max);
        let first = reader.next(Some(client)).await.map_err(SendError::Fault)?;
        let Some(first) = first.filter(|e| e.event.as_deref() == Some("endpoint")) else {
            return Err(SendError::Fault("the first event of the stream is not an endpoint".into()));
        };
        let endpoint = self.url.join(first.data.trim()).map_err(|_| SendError::Fault("the endpoint of the server is not an address".into()))?;
        if endpoint.origin() != self.url.origin() {
            return Err(SendError::Fault(format!("the server named an endpoint at {}, which is another address; the token was not sent there", untrusted::line(endpoint.host_str().unwrap_or("?"), 80))));
        }
        self.st.lock().unwrap().mode = Mode::Legacy(endpoint.clone());
        // The one GET stream of the older transport carries every message, the change notices too.
        client.set_stream(Stream::Open);
        let client = client.clone();
        tokio::spawn(async move {
            loop {
                match reader.next(Some(&client)).await {
                    Ok(Some(event)) => match message_of(&event) {
                        Ok(Some(v)) => {
                            if let Err(reason) = client.handle_value(v).await {
                                return client.fail(reason);
                            }
                        }
                        Ok(None) => {}
                        Err(reason) => return client.fail(reason),
                    },
                    Ok(None) => return client.fail("the event stream of the server ended"),
                    Err(reason) => return client.fail(reason),
                }
            }
        });
        self.post_legacy(&endpoint, init).await
    }

    /// The older transport: any 2xx; the answer comes on the stream.
    async fn post_legacy(&self, endpoint: &Url, msg: &Value) -> Result<(), SendError> {
        let (_, _, version) = self.snapshot();
        let resp = self.post(endpoint, msg, None, version.as_deref()).await?;
        if resp.status().is_success() {
            return Ok(());
        }
        Err(Self::status_error(resp.status().as_u16(), resp).await)
    }
}

#[async_trait]
impl Wire for HttpWire {
    async fn send(&self, client: &Arc<Client>, msg: &Value) -> Result<(), SendError> {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").and_then(Value::as_u64);
        let is_request = id.is_some() && !method.is_empty();
        let is_init = is_request && method == "initialize";
        if is_init {
            self.st.lock().unwrap().init = Some(msg.clone());
        }
        if let (Mode::Legacy(endpoint), _, _) = self.snapshot() {
            return self.post_legacy(&endpoint, msg).await;
        }
        let mut retried = false;
        loop {
            let (mode, sid, version) = self.snapshot();
            let (sent_sid, sent_version) = if is_init { (None, None) } else { (sid.clone(), version) };
            let resp = self.post(&self.url, msg, sent_sid.as_deref(), sent_version.as_deref()).await?;
            let status = resp.status().as_u16();
            if resp.status().is_success() {
                if !is_request {
                    return Ok(());
                }
                if status == 202 {
                    return Err(SendError::Failed("the server answered HTTP 202, which is for notifications, to a request".into()));
                }
                let sse = media(&resp)?;
                if is_init {
                    self.accept_session(&resp)?;
                    self.st.lock().unwrap().mode = Mode::Streamable;
                }
                self.spawn_pump(client, resp, sse, id);
                return Ok(());
            }
            if status == 404 && !is_init && !retried {
                if let Some(old) = sid {
                    retried = true;
                    self.new_session(&old).await?;
                    continue;
                }
            }
            if is_init && mode == Mode::Detecting && (400..500).contains(&status) && status != 429 {
                return self.go_legacy(client, msg, status).await;
            }
            return Err(Self::status_error(status, resp).await);
        }
    }

    fn offer(&self) -> &'static str {
        OFFER
    }

    fn transport(&self) -> &'static str {
        if matches!(self.st.lock().unwrap().mode, Mode::Legacy(_)) {
            "sse"
        } else {
            "streamable-http"
        }
    }

    fn negotiated(&self, result: &Value) -> Result<(), String> {
        let said = result.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
        match ACCEPTED.iter().find(|v| **v == said) {
            Some(v) => {
                self.st.lock().unwrap().version = Some((*v).to_string());
                Ok(())
            }
            None => Err(format!("the server speaks protocol version \"{}\"; KAgent speaks {}", untrusted::line(said, 40), ACCEPTED.join(", "))),
        }
    }

    async fn listen(&self, client: &Arc<Client>, delays: [Duration; 3]) {
        self.change_stream(client, delays).await;
    }

    async fn close(&self) {
        let (mode, sid, version) = self.snapshot();
        if let (Mode::Streamable, Some(sid)) = (mode, sid) {
            let _ = tokio::time::timeout(Duration::from_secs(3), self.call(Method::DELETE, &self.url, Some(&sid), version.as_deref(), None, false, None)).await;
        }
    }
}
