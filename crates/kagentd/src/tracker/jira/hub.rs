//! Which backend is in use, and the credential (time-tracker.md sections 12.2 and 12.3). The hub gives out a `Reader` (reads only) and, for
//! the owner's log route alone, a `Logbook` (section 13.2); the backend it builds never leaves it. The credential is held in memory as long as it is used and kept in the keyring slot
//! `jira` with the origin it was entered for: an address of another origin finds no credential and nothing is sent.

use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use serde_json::{json, Value};

use super::acli::{Acli, SysRunner};
use super::config::JiraSection;
use super::mcp::{Call, Fail, McpJira};
use super::rest::Rest;
use super::shape::Kind;
use super::time::{LocalZone, Zone};
use super::logbook::Logbook;
use super::mirror::Mirror;
use super::{Backend, Clock, JiraError, RealClock, Reader};
use crate::secrets::TokenStore;
use crate::tracker::evidence::sys::Sys;

/// The MCP servers the owner added, and a way to call one.
pub trait McpDir: Send + Sync {
    fn has_server(&self, name: &str) -> bool;
    fn caller(&self, name: &str) -> Arc<dyn Call>;
}

/// The real directory: the daemon's MCP client.
pub struct RealDir(pub Arc<crate::mcp_client::Mcp>);

struct RealCall {
    mcp: Arc<crate::mcp_client::Mcp>,
    server: String,
}

#[async_trait]
impl Call for RealCall {
    async fn call(&self, tool: &str, args: Value) -> Result<String, Fail> {
        match self.mcp.call(&self.server, tool, args, None).await {
            Ok(out) if out.is_error => Err(Fail::Tool(out.text)),
            Ok(out) => Ok(out.text),
            Err(e) => Err(Fail::Down(e)),
        }
    }
}

impl McpDir for RealDir {
    fn has_server(&self, name: &str) -> bool {
        self.0.cfg.lock().unwrap().server(name).is_some()
    }
    fn caller(&self, name: &str) -> Arc<dyn Call> {
        Arc::new(RealCall { mcp: self.0.clone(), server: name.to_string() })
    }
}

/// The origin of an address: `https://host:port`.
pub fn origin_of(address: &str) -> String {
    reqwest::Url::parse(address).map(|u| u.origin().ascii_serialization()).unwrap_or_default()
}

/// The REST target in words: the origin and the context path (a Server at `https://h/jira` is not the one at `https://h/other`), no
/// trailing slash, no query, no fragment, no user.
pub fn site_of(address: &str) -> String {
    match reqwest::Url::parse(address) {
        Ok(u) if u.has_host() => format!("{}{}", u.origin().ascii_serialization(), u.path().trim_end_matches('/')),
        _ => String::new(),
    }
}

/// The backend built for one configuration (its key), and the reader over it. Private: the backend never leaves the hub.
type Cached = (String, Arc<dyn Backend>, Arc<Reader>);

pub struct Hub {
    store: TokenStore,
    dir: RwLock<Option<Arc<dyn McpDir>>>,
    sys: RwLock<Sys>,
    clock: Arc<dyn Clock>,
    zone: Arc<dyn Zone>,
    /// The stored secret (origin and token) once read, `Some(None)` when there is none.
    secret: Mutex<Option<Option<(String, String)>>>,
    cached: Mutex<Option<Cached>>,
    last: Mutex<Option<Value>>,
}

impl Hub {
    pub fn new(store: TokenStore) -> Self {
        Self { store, dir: RwLock::new(None), sys: RwLock::new(Sys::real()), clock: Arc::new(RealClock), zone: Arc::new(LocalZone), secret: Mutex::new(None), cached: Mutex::new(None), last: Mutex::new(None) }
    }

    pub fn with_parts(store: TokenStore, sys: Sys, clock: Arc<dyn Clock>, zone: Arc<dyn Zone>, dir: Option<Arc<dyn McpDir>>) -> Self {
        let hub = Self::new(store);
        *hub.sys.write().unwrap() = sys;
        *hub.dir.write().unwrap() = dir;
        Self { clock, zone, ..hub }
    }

    pub fn set_dir(&self, dir: Arc<dyn McpDir>) {
        *self.dir.write().unwrap() = Some(dir);
    }

    async fn secret(&self) -> Option<(String, String)> {
        if let Some(s) = self.secret.lock().unwrap().clone() {
            return s;
        }
        let read = self.store.get().await.ok().flatten().and_then(|raw| raw.split_once('\n').map(|(o, t)| (o.to_string(), t.to_string())));
        *self.secret.lock().unwrap() = Some(read.clone());
        read
    }

    fn forget(&self) {
        *self.secret.lock().unwrap() = None;
        *self.cached.lock().unwrap() = None;
        *self.last.lock().unwrap() = None;
    }

    /// The owner's credential for the address in `cfg` (never the agent's: no tool and no agent route reaches this).
    pub async fn set_credential(&self, cfg: &JiraSection, token: &str) -> Result<(), String> {
        let token = token.trim();
        if token.is_empty() || token.len() > 4096 || token.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("the credential is one line of text without spaces".into());
        }
        if cfg.address.is_empty() {
            return Err("set the Jira address first: the credential is kept for that address only".into());
        }
        let origin = origin_of(&cfg.address);
        if origin.is_empty() {
            return Err("the Jira address is not an address".into());
        }
        self.store.set(&format!("{origin}\n{token}")).await.map_err(|_| "the credential could not be stored".to_string())?;
        self.forget();
        Ok(())
    }

    pub async fn clear_credential(&self) -> Result<(), String> {
        self.store.clear().await.map_err(|_| "the credential could not be cleared".to_string())?;
        self.forget();
        Ok(())
    }

    fn mcp_ready(&self, cfg: &JiraSection) -> bool {
        !cfg.mcp_server.is_empty() && self.dir.read().unwrap().as_ref().is_some_and(|d| d.has_server(&cfg.mcp_server))
    }

    fn acli_ready(&self) -> bool {
        self.sys.read().unwrap().which("acli").is_some()
    }

    async fn rest_ready(&self, cfg: &JiraSection) -> Result<bool, &'static str> {
        if cfg.address.is_empty() {
            return Err("no address");
        }
        if cfg.kind == "cloud" && cfg.email.is_empty() {
            return Err("no email");
        }
        match self.secret().await {
            Some((origin, _)) if origin == origin_of(&cfg.address) => Ok(true),
            Some(_) => Err("the credential was entered for another address"),
            None => Err("no credential"),
        }
    }

    /// Which backend is in use, and why: `(chosen, why, available)`.
    pub async fn choice(&self, cfg: &JiraSection) -> (Option<&'static str>, String, Value) {
        let (mcp, acli) = (self.mcp_ready(cfg), self.acli_ready());
        let rest = self.rest_ready(cfg).await;
        let available = json!({"mcp": mcp, "acli": acli, "rest": rest.is_ok()});
        let why_not = |name: &str| match name {
            "mcp" => "no MCP server is named for Jira, or it is not in mcp.json".to_string(),
            "acli" => "acli is not installed".to_string(),
            _ => format!("REST: {}", rest.as_ref().err().copied().unwrap_or("")),
        };
        let pick = match cfg.backend.as_str() {
            "auto" => ["mcp", "acli", "rest"].into_iter().find(|n| match *n { "mcp" => mcp, "acli" => acli, _ => rest.is_ok() }),
            forced => [forced].into_iter().find(|n| match *n { "mcp" => mcp, "acli" => acli, _ => rest.is_ok() }).map(|_| match forced { "mcp" => "mcp", "acli" => "acli", _ => "rest" }),
        };
        match pick {
            Some(n) => (Some(n), if cfg.backend == "auto" { "the first available, in the order MCP, acli, REST".into() } else { "chosen in settings".into() }, available),
            None if cfg.backend == "auto" => (None, format!("none is available ({}; {}; {})", why_not("mcp"), why_not("acli"), why_not("rest")), available),
            None => (None, why_not(&cfg.backend), available),
        }
    }

    /// The backend in use and its reader, built once per settings; `NotConfigured` when there is none (nothing is asked of anyone then).
    async fn built(&self, cfg: &JiraSection) -> Result<(Arc<dyn Backend>, Arc<Reader>), JiraError> {
        let (chosen, _, _) = self.choice(cfg).await;
        let Some(name) = chosen else { return Err(JiraError::NotConfigured) };
        let key = format!("{name}|{}|{}|{}|{}|{}", cfg.kind, cfg.address, cfg.email, cfg.mcp_server, cfg.allow_local);
        if let Some((k, b, r)) = self.cached.lock().unwrap().clone() {
            if k == key {
                return Ok((b, r));
            }
        }
        let backend: Arc<dyn Backend> = match name {
            "mcp" => Arc::new(McpJira::new(self.dir.read().unwrap().as_ref().ok_or(JiraError::NotConfigured)?.caller(&cfg.mcp_server), self.clock.clone(), self.zone.clone())),
            "acli" => Arc::new(Acli::new(Arc::new(SysRunner(self.sys.read().unwrap().clone())), self.clock.clone(), self.zone.clone())),
            _ => {
                let url = crate::mcp_client::remote::check_url(&cfg.address, cfg.allow_local).map_err(JiraError::Invalid)?;
                let (_, token) = self.secret().await.ok_or(JiraError::NotConfigured)?;
                let kind = if cfg.kind == "server" { Kind::Server } else { Kind::Cloud };
                Arc::new(Rest::new(kind, url, &cfg.email, &token, self.clock.clone(), self.zone.clone())?)
            }
        };
        let reader = Arc::new(Reader::new(backend.clone(), self.zone.clone()));
        *self.cached.lock().unwrap() = Some((key, backend.clone(), reader.clone()));
        Ok((backend, reader))
    }

    /// The reader of the backend in use.
    pub async fn reader(&self, cfg: &JiraSection) -> Result<Arc<Reader>, JiraError> {
        Ok(self.built(cfg).await?.1)
    }

    /// The writes, for the owner's log route only (time-tracker.md section 13.2; a test reads the sources for every caller).
    pub async fn logbook(&self, cfg: &JiraSection) -> Result<Logbook, JiraError> {
        Ok(Logbook::new(self.built(cfg).await?.0))
    }

    /// The issue writes, for the owner's ticket mirror routes only (tickets.md section 16.6; a test reads the sources for every caller).
    /// Only the ticket mirror can make a `Pass` (`tickets::jira`), so only it gets the issue writes.
    pub async fn mirror(&self, cfg: &JiraSection, _pass: &crate::tickets::jira::Pass) -> Result<Mirror, JiraError> {
        Ok(Mirror::new(self.built(cfg).await?.0))
    }

    /// The address of an issue in the browser: `<the REST address>/browse/<key>`, built from the setting and a checked key, never taken
    /// from an answer; empty for the other backends (their site's address is not known).
    pub async fn issue_url(&self, cfg: &JiraSection, key: &str) -> String {
        match (self.choice(cfg).await.0, super::key_ok(key)) {
            (Some("rest"), Ok(k)) if k == key => match reqwest::Url::parse(&cfg.address) {
                Ok(mut u) => {
                    let path = format!("{}/browse/{k}", u.path().trim_end_matches('/'));
                    u.set_path(&path);
                    u.set_query(None);
                    u.set_fragment(None);
                    u.to_string()
                }
                Err(_) => String::new(),
            },
            _ => String::new(),
        }
    }

    /// Where a write goes, in words (section 13.4): the origin of the REST address, the MCP server, acli; empty when nothing is connected.
    pub async fn site(&self, cfg: &JiraSection) -> String {
        match self.choice(cfg).await.0 {
            Some("mcp") => format!("MCP server {}", cfg.mcp_server),
            Some("acli") => "acli (its own login)".into(),
            Some(_) => site_of(&cfg.address),
            None => String::new(),
        }
    }

    /// The zone the backends write starts in.
    pub fn zone(&self) -> Arc<dyn Zone> {
        self.zone.clone()
    }

    /// The Test button: who am I, and nothing else.
    pub async fn test(&self, cfg: &JiraSection) -> Value {
        let at = chrono::Utc::now().timestamp();
        let out = match self.reader(cfg).await {
            Ok(r) => r.whoami().await.map(|me| json!({"ok": true, "me": me, "backend": r.name(), "state": "ready", "message": format!("connected as {}", if me.name.is_empty() { &me.id } else { &me.name }), "at": at})),
            Err(e) => Err(e),
        };
        let v = out.unwrap_or_else(|e| json!({"ok": false, "state": e.state(), "message": e.to_string(), "at": at}));
        *self.last.lock().unwrap() = Some(v.clone());
        v
    }

    /// What the page shows; no secret, no request.
    pub async fn view(&self, cfg: &JiraSection) -> Value {
        let (chosen, why, available) = self.choice(cfg).await;
        let has = self.secret().await.is_some_and(|(o, _)| o == origin_of(&cfg.address));
        let last = self.last.lock().unwrap().clone();
        let state = match (&chosen, &last) {
            (None, _) => "notConfigured".to_string(),
            (Some(_), Some(l)) if l["ok"] == false => l["state"].as_str().unwrap_or("unavailable").to_string(),
            _ => "ready".to_string(),
        };
        let site = self.site(cfg).await;
        json!({"backend": {"chosen": chosen, "why": why, "available": available, "setting": cfg.backend}, "site": site, "kind": cfg.kind, "address": cfg.address, "email": cfg.email, "mcpServer": cfg.mcp_server, "hasCredential": has, "state": state, "lastTest": last})
    }
}
