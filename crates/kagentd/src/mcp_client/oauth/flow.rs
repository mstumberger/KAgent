//! The attempt of a sign-in (mcp-client.md sections 9.5 and 9.7): the client (registered for this attempt, or typed by the owner), a
//! fresh PKCE verifier and `state`, the one-time listener, the address the owner's browser opens, and the code for tokens. Only the
//! owner's route or command starts one; the daemon never opens a browser.

use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::{Method, Url};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use super::canon::origin_of;
use super::discover::{Approve, Confirm, Step};
use super::fetch::{json_object, text, Body, Net};
use super::listener::{self, random, Outcome};
use super::{token_call, ClientReg, Meta, Record};
use crate::mcp_client::config::Auth;
use crate::mcp_client::Mcp;

/// How long the listener waits for the browser.
pub const LIMIT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq)]
pub enum End {
    SignedIn,
    Failed(String),
    Cancelled,
    TimedOut,
}

impl End {
    pub fn word(&self) -> &'static str {
        match self {
            Self::SignedIn => "signed-in",
            Self::Failed(_) => "failed",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timed-out",
        }
    }
    pub fn note(&self) -> Option<String> {
        match self {
            Self::Failed(t) => Some(t.clone()),
            Self::TimedOut => Some("the browser did not come back within 5 minutes".into()),
            _ => None,
        }
    }
}

/// An attempt that waits for the browser.
pub struct Attempt {
    /// Unix seconds.
    pub ends_at: i64,
    cancel: watch::Sender<bool>,
    done: watch::Sender<Option<End>>,
}

/// What the start of a sign-in answers.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Confirm(Confirm),
    /// No registration: the owner registers this redirect by hand and types the client id.
    Client { redirect: String, auth_origin: String },
    /// The address the owner's browser opens; the listener waits until `ends_at`.
    Browser { url: String, ends_at: i64 },
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn no_random() -> String {
    "the system gave no random bytes for the sign-in".into()
}

/// A client id or secret: visible ASCII, no space, not too long.
fn plain(value: &str, what: &str) -> Result<String, String> {
    let v = value.trim();
    if v.is_empty() || v.len() > 1024 || !v.bytes().all(|b| (0x21..0x7f).contains(&b)) {
        return Err(format!("the {what} is empty, too long, or has a space or a character that cannot be sent"));
    }
    Ok(v.to_string())
}

/// Dynamic client registration (RFC 7591 field names, not read today): a public client with the attempt's redirect.
async fn register(net: &Net, endpoint: &str, local: bool, redirect: &str) -> Result<ClientReg, String> {
    let url = Url::parse(endpoint).map_err(|_| "the registration endpoint is not an address".to_string())?;
    let body = json!({"client_name": "KAgent", "redirect_uris": [redirect], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none"});
    let a = net.send(Method::POST, &url, local, &[("accept", "application/json")], Body::Json(body)).await.map_err(|e| e.text)?;
    if !(200..300).contains(&a.status) {
        return Err(format!("the sign-in server refused to register KAgent (HTTP {})", a.status));
    }
    let m = json_object(&a, "registration answer")?;
    let id = text(&m, "client_id", 1024).ok_or("the registration answer has no client_id")?;
    Ok(ClientReg { id, secret: text(&m, "client_secret", 4096), by_hand: false, redirect: None })
}

impl Mcp {
    /// The owner's tick for a URL: the server's own origin has the entry's, another approved origin the confirmation's.
    pub(crate) fn oauth_local(&self, name: &str, record: &Record, url: &str) -> bool {
        let origin = Url::parse(url).map(|u| origin_of(&u)).unwrap_or_default();
        if origin == record.mcp_origin {
            self.server_config(name).is_some_and(|c| c.local)
        } else {
            record.auth_local
        }
    }

    /// Start (or go on with) a sign-in: the confirmation, the client form, or the address for the browser.
    pub async fn oauth_start(self: &Arc<Self>, name: &str, approve: Option<Approve>) -> Result<Start, String> {
        let (cfg, _) = self.oauth_entry(name)?;
        if cfg.headers.iter().any(|h| h.eq_ignore_ascii_case("authorization")) {
            return Err("this server sends your own Authorization header: remove the server and add it again without it to sign in".into());
        }
        let meta = match self.oauth_prepare(name, approve).await? {
            Step::Confirm(c) => return Ok(Start::Confirm(c)),
            Step::Ready(m) => m,
        };
        self.oauth_cancel(name);
        let record = self.oauth.read(name).await?;
        let net = self.oauth_net();
        let (l, port, path, client) = match record.client.clone().filter(|c| c.by_hand) {
            Some(c) => {
                let fixed = c.redirect.as_deref().and_then(|r| Url::parse(r).ok()).ok_or("the redirect of your client is lost: remove the server and add it again")?;
                let (l, port) = listener::bind(fixed.port().unwrap_or(0)).await?;
                (l, port, fixed.path().to_string(), c)
            }
            None => {
                let Some(reg) = meta.registration_endpoint.clone() else { return self.hand_step(name, &meta).await };
                let (l, port) = listener::bind(0).await?;
                let path = format!("/kagent-oauth/{}", random(16).ok_or_else(no_random)?);
                match register(&net, &reg, self.oauth_local(name, &record, &reg), &format!("http://127.0.0.1:{port}{path}")).await {
                    Ok(c) => (l, port, path, c),
                    Err(_) if meta.fallback => return self.hand_step(name, &meta).await,
                    Err(e) => return Err(e),
                }
            }
        };
        let redirect = format!("http://127.0.0.1:{port}{path}");
        let state = random(32).ok_or_else(no_random)?;
        let verifier = random(48).ok_or_else(no_random)?;
        let mut url = Url::parse(&meta.authorization_endpoint).map_err(|_| "the authorization endpoint is not an address".to_string())?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code").append_pair("client_id", &client.id).append_pair("redirect_uri", &redirect).append_pair("state", &state);
            q.append_pair("code_challenge", &challenge_of(&verifier)).append_pair("code_challenge_method", "S256").append_pair("resource", &meta.resource);
            if !meta.scopes.is_empty() {
                q.append_pair("scope", &meta.scopes.join(" "));
            }
        }
        let limit = *self.oauth.limit.lock().unwrap();
        let ends_at = chrono::Utc::now().timestamp() + limit.as_secs() as i64;
        let (cancel, cancelled) = watch::channel(false);
        let attempt = Arc::new(Attempt { ends_at, cancel, done: watch::channel(None).0 });
        self.oauth.attempts.lock().unwrap().insert(name.to_string(), attempt.clone());
        self.oauth.ended.lock().unwrap().remove(name);
        let (mcp, name_owned) = (self.clone(), name.to_string());
        tokio::spawn(async move {
            let end = match listener::serve(l, path, state, limit, cancelled).await {
                Outcome::Code(code) => mcp.oauth_finish(&name_owned, &meta, client, &code, &verifier, &redirect).await,
                Outcome::Refused(e) => End::Failed(format!("the sign-in server said: {e}")),
                Outcome::TimedOut => End::TimedOut,
                Outcome::Cancelled => End::Cancelled,
            };
            {
                let mut all = mcp.oauth.attempts.lock().unwrap();
                if all.get(&name_owned).is_some_and(|a| Arc::ptr_eq(a, &attempt)) {
                    all.remove(&name_owned);
                    mcp.oauth.ended.lock().unwrap().insert(name_owned.clone(), end.clone());
                }
            }
            attempt.done.send_replace(Some(end));
        });
        Ok(Start::Browser { url: url.to_string(), ends_at })
    }

    /// The code for tokens; on success the tokens, the client and the metadata are kept together, the entry becomes `auth: oauth`, and
    /// the server is connected again.
    async fn oauth_finish(self: &Arc<Self>, name: &str, meta: &Meta, client: ClientReg, code: &str, verifier: &str, redirect: &str) -> End {
        let record = match self.oauth.read(name).await {
            Ok(r) => r,
            Err(e) => return End::Failed(e),
        };
        let local = self.oauth_local(name, &record, &meta.token_endpoint);
        let tokens = match token_call::exchange(&self.oauth_net(), meta, local, &client, code, verifier, redirect).await {
            Ok(t) => t,
            Err(e) => return End::Failed(e.text().to_string()),
        };
        let stored = self
            .oauth
            .update(name, |r| {
                r.tokens = Some(tokens);
                r.client = Some(client);
                r.meta = Some(meta.clone());
                r.again = false;
                r.hand_redirect = None;
            })
            .await;
        if let Err(e) = stored {
            return End::Failed(e);
        }
        let changed = {
            let mut cfg = self.cfg.lock().unwrap();
            cfg.server_mut(name).filter(|s| s.auth != Auth::Oauth).map(|s| s.auth = Auth::Oauth).is_some()
        };
        if changed {
            self.save();
        }
        if self.server_config(name).is_some_and(|c| c.enabled) {
            let mcp = self.clone();
            let name = name.to_string();
            tokio::spawn(async move {
                let _ = mcp.restart(&name).await;
            });
        }
        End::SignedIn
    }

    /// No registration: the redirect the owner registers by hand (chosen once, kept until he typed his client id).
    async fn hand_step(&self, name: &str, meta: &Meta) -> Result<Start, String> {
        let known = self.oauth.read(name).await?.hand_redirect;
        let redirect = match known {
            Some(r) => r,
            None => {
                let (l, port) = listener::bind(0).await?;
                drop(l);
                format!("http://127.0.0.1:{port}/kagent-oauth/{}", random(16).ok_or_else(no_random)?)
            }
        };
        let keep = redirect.clone();
        self.oauth.update(name, |r| r.hand_redirect = Some(keep)).await?;
        let auth_origin = Url::parse(&meta.authorization_endpoint).map(|u| origin_of(&u)).unwrap_or_default();
        Ok(Start::Client { redirect, auth_origin })
    }

    /// The client id (and secret) the owner registered by hand for the redirect he was shown.
    pub async fn oauth_client(&self, name: &str, id: &str, secret: Option<&str>) -> Result<(), String> {
        self.oauth_entry(name)?;
        let id = plain(id, "client id")?;
        let secret = secret.filter(|s| !s.trim().is_empty()).map(|s| plain(s, "client secret")).transpose()?;
        let redirect = self.oauth.read(name).await?.hand_redirect.ok_or("press Sign in first: KAgent then shows the redirect address to register")?;
        self.oauth.update(name, |r| r.client = Some(ClientReg { id, secret, by_hand: true, redirect: Some(redirect) })).await
    }

    /// End the attempt of a server, if one waits: its listener closes at once.
    pub fn oauth_cancel(&self, name: &str) -> bool {
        let attempt = self.oauth.attempts.lock().unwrap().get(name).cloned();
        attempt.map(|a| a.cancel.send_replace(true)).is_some()
    }

    /// The end of the attempt of a server, waiting at most `max`; `None`: it still waits.
    pub async fn oauth_wait(&self, name: &str, max: Duration) -> Result<Option<End>, String> {
        let attempt = self.oauth.attempts.lock().unwrap().get(name).cloned();
        let Some(a) = attempt else {
            return self.oauth.ended.lock().unwrap().get(name).cloned().map(Some).ok_or_else(|| "no sign-in of this server is waiting".to_string());
        };
        let mut rx = a.done.subscribe();
        let end = async {
            loop {
                if let Some(e) = rx.borrow_and_update().clone() {
                    return e;
                }
                if rx.changed().await.is_err() {
                    return End::Cancelled;
                }
            }
        };
        Ok(tokio::time::timeout(max, end).await.ok())
    }

    /// The attempt that waits, if any: its end time.
    pub fn oauth_waiting(&self, name: &str) -> Option<i64> {
        self.oauth.attempts.lock().unwrap().get(name).map(|a| a.ends_at)
    }
}
