//! The sign-in of a server at an address (mcp-client.md section 9, C2d): discovery, the owner's yes for another origin, registration,
//! the attempt with PKCE and a one-time loopback listener, and the tokens. Every token lives in the sign-in store (`Vault`: the keyring,
//! or `<config>/mcp-oauth.secret`), never in `mcp.json`, a view, a log or an error.

pub mod bearer;
pub mod canon;
pub mod discover;
pub mod fetch;
pub mod flow;
pub mod http;
pub mod listener;
pub mod token_call;
#[cfg(test)]
pub(crate) mod fake_as;
#[cfg(test)]
pub(crate) mod sock_probe;
#[cfg(test)]
mod tests_discover;
#[cfg(test)]
mod tests_flow;
#[cfg(test)]
mod tests_tokens;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex as AsyncMutex;

/// The mark of a fault that means "sign in" rather than "failed" (a control character: no text of a server can carry one, every such
/// text passes `untrusted::line`).
const MARK: char = '\u{1}';

/// A fault's reason that puts the server in the state `sign-in` with this sentence.
pub fn mark(sentence: &str) -> String {
    format!("{MARK}{sentence}")
}

/// The sentence of a marked reason.
pub fn sign_in_reason(reason: &str) -> Option<&str> {
    reason.strip_prefix(MARK)
}

/// What a tool call of a server that waits for the sign-in answers (section 9.2): never a sign-in of its own.
pub fn tool_sentence(name: &str, why: &str) -> String {
    format!("{why}: sign in to {name} in Settings -> MCP servers (or: kagent mcp login {name})")
}

/// Where the sign-in records are kept: one JSON text for every server.
#[async_trait]
pub trait Vault: Send + Sync {
    async fn get(&self) -> Result<Option<String>, String>;
    /// An empty text forgets the whole.
    async fn set(&self, text: &str) -> Result<(), String>;
}

#[async_trait]
impl Vault for crate::secrets::TokenStore {
    async fn get(&self) -> Result<Option<String>, String> {
        crate::secrets::TokenStore::get(self).await.map_err(|_| "the sign-in store could not be read".to_string())
    }
    async fn set(&self, text: &str) -> Result<(), String> {
        let done = if text.is_empty() { self.clear().await } else { crate::secrets::TokenStore::set(self, text).await };
        done.map_err(|_| "the sign-in store could not be written".to_string())
    }
}

/// What a sign-in used of the authorization server (9.4): not secret, kept so a renewal needs no discovery.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Meta {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub registration_endpoint: Option<String>,
    #[serde(default)]
    pub revocation_endpoint: Option<String>,
    /// The canonical URI of the server (9.6).
    pub resource: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    /// `2025-06-18` (protected resource metadata) or `2025-03-26` (the base URL).
    pub version: String,
    /// The 2025-03-26 fallback endpoints (no metadata): a `/register` that fails means a client typed by hand.
    #[serde(default)]
    pub fallback: bool,
}

/// The client KAgent is at the authorization server.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClientReg {
    pub id: String,
    #[serde(default)]
    pub secret: Option<String>,
    /// Typed by the owner (kept until the server is removed), or registered for one attempt.
    #[serde(default)]
    pub by_hand: bool,
    /// A hand client's fixed redirect (9.5).
    #[serde(default)]
    pub redirect: Option<String>,
}

impl std::fmt::Debug for ClientReg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClientReg {{ id: {:?}, secret: {}, by_hand: {}, redirect: {:?} }}", self.id, if self.secret.is_some() { "<set>" } else { "none" }, self.by_hand, self.redirect)
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tokens {
    pub access: String,
    #[serde(default)]
    pub refresh: Option<String>,
    /// Unix seconds; none: unknown (used until a 401).
    #[serde(default)]
    pub expires_at: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens {{ access: <set>, refresh: {}, expires_at: {:?} }}", if self.refresh.is_some() { "<set>" } else { "none" }, self.expires_at)
    }
}

/// One server's sign-in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    /// The origin of the server the approvals were given for; another origin forgets them.
    #[serde(default)]
    pub mcp_origin: String,
    /// The origins the owner said yes to for this server (9.4 step 5).
    #[serde(default)]
    pub approved: Vec<String>,
    /// The owner's "on my network" for the approved origins that are not the server's own.
    #[serde(default)]
    pub auth_local: bool,
    #[serde(default)]
    pub meta: Option<Meta>,
    #[serde(default)]
    pub client: Option<ClientReg>,
    #[serde(default)]
    pub tokens: Option<Tokens>,
    /// A renewal was refused: "sign in again".
    #[serde(default)]
    pub again: bool,
    /// The redirect shown to the owner to register by hand, until he types the client id (9.5).
    #[serde(default)]
    pub hand_redirect: Option<String>,
}

impl Record {
    fn secrets(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(t) = &self.tokens {
            out.push(t.access.clone());
            out.extend(t.refresh.clone());
        }
        if let Some(c) = &self.client {
            out.extend(c.secret.clone());
        }
        out
    }
}

pub type Records = BTreeMap<String, Record>;

/// The sign-in state of the module: the store (read once, then kept), and every secret of it for the redactor.
pub struct OAuth {
    vault: Arc<dyn Vault>,
    /// The test seam `KAGENT_FAKE_OAUTH_HTTP` (debug builds only): plain http to a loopback sign-in server.
    http_loopback: AtomicBool,
    store: AsyncMutex<Option<Records>>,
    values: Mutex<Vec<String>>,
    /// The attempt of each server that waits for the browser (one at a time per server), and how the last one ended.
    pub(crate) attempts: Mutex<std::collections::HashMap<String, Arc<flow::Attempt>>>,
    pub(crate) ended: Mutex<std::collections::HashMap<String, flow::End>>,
    /// The time limit of an attempt (5 minutes; a test shortens it).
    pub(crate) limit: Mutex<std::time::Duration>,
    /// One renewal at a time per server (section 9.8).
    pub(crate) renewing: Mutex<std::collections::HashMap<String, Arc<AsyncMutex<()>>>>,
    /// What the page shows of each record (never a secret), for the view, which does not wait for the store.
    summaries: Mutex<std::collections::HashMap<String, Summary>>,
}

/// The state of a sign-in as the card shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub signed_in: bool,
    pub expires_at: Option<i64>,
    pub renews: bool,
    pub again: bool,
    pub auth_origin: Option<String>,
    pub scopes: Vec<String>,
}

impl Summary {
    fn of(r: &Record) -> Self {
        let auth_origin = r.meta.as_ref().and_then(|m| reqwest::Url::parse(&m.authorization_endpoint).ok()).map(|u| canon::origin_of(&u));
        Self {
            signed_in: r.tokens.is_some(),
            expires_at: r.tokens.as_ref().and_then(|t| t.expires_at),
            renews: r.tokens.as_ref().is_some_and(|t| t.refresh.is_some()),
            again: r.again,
            auth_origin,
            scopes: r.meta.as_ref().map(|m| m.scopes.clone()).unwrap_or_default(),
        }
    }
}

impl OAuth {
    pub fn new(vault: Arc<dyn Vault>, http_loopback: bool) -> Self {
        Self { vault, http_loopback: AtomicBool::new(http_loopback), store: AsyncMutex::new(None), values: Mutex::new(Vec::new()), attempts: Default::default(), ended: Default::default(), limit: Mutex::new(flow::LIMIT), renewing: Default::default(), summaries: Default::default() }
    }

    pub fn http_loopback(&self) -> bool {
        self.http_loopback.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn set_http_loopback(&self, on: bool) {
        self.http_loopback.store(on, Ordering::Relaxed);
    }

    async fn load(&self, slot: &mut Option<Records>) -> Result<(), String> {
        if slot.is_none() {
            let text = self.vault.get().await?;
            let records: Records = match text {
                None => Records::new(),
                Some(t) => serde_json::from_str(&t).map_err(|_| "the sign-in store does not parse".to_string())?,
            };
            self.remember(&records);
            *slot = Some(records);
        }
        Ok(())
    }

    /// The page's view of a server's sign-in.
    pub fn summary(&self, name: &str) -> Summary {
        self.summaries.lock().unwrap().get(name).cloned().unwrap_or_default()
    }

    /// Read the store once (the daemon's start), so the page shows the state before the first request.
    pub async fn warm(&self) {
        let mut slot = self.store.lock().await;
        if let Err(e) = self.load(&mut slot).await {
            tracing::warn!("MCP sign-in store: {e}");
        }
    }

    /// Every secret seen stays in the redactor's list for the life of the daemon, also after it was deleted from the store.
    fn remember(&self, records: &Records) {
        *self.summaries.lock().unwrap() = records.iter().map(|(k, r)| (k.clone(), Summary::of(r))).collect();
        let mut found: Vec<String> = self.values.lock().unwrap().clone();
        found.extend(records.values().flat_map(Record::secrets).filter(|v| v.len() >= 4));
        found.sort();
        found.dedup();
        found.sort_by_key(|v| std::cmp::Reverse(v.len()));
        *self.values.lock().unwrap() = found;
    }

    /// Every token, refresh token and client secret: for the redactor.
    pub fn secret_values(&self) -> Vec<String> {
        self.values.lock().unwrap().clone()
    }

    /// The record of a server (a default one when there is none).
    pub async fn read(&self, name: &str) -> Result<Record, String> {
        let mut slot = self.store.lock().await;
        self.load(&mut slot).await?;
        Ok(slot.as_ref().and_then(|r| r.get(name).cloned()).unwrap_or_default())
    }

    /// Change a server's record and write the whole store, one change at a time.
    pub async fn update<R>(&self, name: &str, f: impl FnOnce(&mut Record) -> R) -> Result<R, String> {
        let mut slot = self.store.lock().await;
        self.load(&mut slot).await?;
        let mut records = slot.clone().unwrap_or_default();
        let mut record = records.get(name).cloned().unwrap_or_default();
        let out = f(&mut record);
        if record == Record::default() {
            records.remove(name);
        } else {
            records.insert(name.to_string(), record);
        }
        let text = if records.is_empty() { String::new() } else { serde_json::to_string(&records).unwrap_or_default() };
        self.vault.set(&text).await?;
        self.remember(&records);
        *slot = Some(records);
        Ok(out)
    }

    /// Forget a server's record (Remove).
    pub async fn forget(&self, name: &str) -> Result<(), String> {
        self.update(name, |r| *r = Record::default()).await
    }
}

/// A vault in memory, for the tests.
#[cfg(test)]
#[derive(Default)]
pub struct MemVault(pub Mutex<Option<String>>);

#[cfg(test)]
#[async_trait]
impl Vault for MemVault {
    async fn get(&self) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    async fn set(&self, text: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = (!text.is_empty()).then(|| text.to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_store_keeps_records_apart_writes_through_the_file_private_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp-oauth.secret");
        let o = OAuth::new(Arc::new(crate::secrets::TokenStore::File(path.clone())), false);
        assert_eq!(o.read("a").await.unwrap(), Record::default());
        o.update("a", |r| r.tokens = Some(Tokens { access: "acc-1111".into(), refresh: Some("ref-2222".into()), expires_at: Some(5) })).await.unwrap();
        o.update("b", |r| r.approved = vec!["https://auth.example".into()]).await.unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(o.secret_values(), ["acc-1111", "ref-2222"]);
        let again = OAuth::new(Arc::new(crate::secrets::TokenStore::File(path.clone())), false);
        assert_eq!(again.read("a").await.unwrap().tokens.unwrap().access, "acc-1111", "read back from the file");
        assert!(!format!("{:?}", again.read("a").await.unwrap()).contains("acc-1111"), "Debug never prints a token");
        again.forget("a").await.unwrap();
        again.forget("b").await.unwrap();
        assert!(!path.exists(), "an empty store is no file");
    }
}
