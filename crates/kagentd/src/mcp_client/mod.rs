//! KAgent as an MCP client (mcp-client.md): the servers the owner added (local commands over stdio), the child process of each, the
//! protocol, the limits, and the state the page shows. The tools they offer to the model are in `tools.rs`.

pub mod address;
pub mod args;
pub mod config;
pub mod connect;
pub mod http;
pub mod http_remote;
mod http_stream;
pub mod http_wire;
pub mod oauth;
pub mod ops;
pub mod paste;
pub mod process;
pub mod proto;
pub mod remote;
mod run;
pub mod session;
pub mod sse_pump;
pub mod tools;
pub mod untrusted;
mod view;
pub mod wire;
#[cfg(test)]
mod http_fake;
#[cfg(test)]
mod http_guard_tests;
#[cfg(test)]
mod http_safety_tests;
#[cfg(test)]
mod http_stream_tests;
#[cfg(test)]
mod http_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod mcp_zcode_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tools_tests;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_core::protocol::AgentEvent;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use config::{McpConfig, ServerConfig};
use proto::RemoteTool;
use session::Client;

/// The limits of a server (mcp-client.md sections 2 and 3). A test shortens them.
#[derive(Debug, Clone)]
pub struct Limits {
    pub init: Duration,
    pub list: Duration,
    pub call_default: Duration,
    pub call_max: Duration,
    pub max_line: usize,
    /// A re-list of tools begins at least this long after the last one began (a server cannot make KAgent list without end).
    pub relist_gap: Duration,
    /// A result is cut to this many characters.
    pub result_chars: usize,
    /// The wait before the first, second and third restart; a fourth start in `window` is refused.
    pub restart_delays: [Duration; 3],
    pub window: Duration,
    pub log_cap: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            init: Duration::from_secs(20),
            list: Duration::from_secs(20),
            call_default: Duration::from_secs(60),
            call_max: Duration::from_secs(300),
            max_line: 4 * 1024 * 1024,
            relist_gap: Duration::from_secs(2),
            result_chars: 100_000,
            restart_delays: [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)],
            window: Duration::from_secs(600),
            log_cap: 256 * 1024,
        }
    }
}

pub struct Deps {
    pub config_path: PathBuf,
    pub secret_path: PathBuf,
    pub log_dir: PathBuf,
    pub home: PathBuf,
    /// The daemon's environment: read only through the allow list.
    pub daemon_env: Vec<(String, String)>,
    pub systemd_run: Option<PathBuf>,
    pub events: broadcast::Sender<AgentEvent>,
    /// `settings.mcp.enabled`.
    pub master: Arc<dyn Fn() -> bool + Send + Sync>,
    pub redact: Option<Redactor>,
    /// The rules about where a server at an address may be reached (`connect::Open` has none).
    pub admit: Arc<dyn http_wire::Admit>,
    /// Where the sign-in tokens are kept (section 9.8): the keyring, or `<config>/mcp-oauth.secret`.
    pub oauth_vault: Arc<dyn oauth::Vault>,
    /// The test seam `KAGENT_FAKE_OAUTH_HTTP`: plain http to a loopback sign-in server (debug builds only, section 9.3).
    pub oauth_http_loopback: bool,
    pub limits: Limits,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Not enabled, or the master switch is off.
    Off,
    /// Enabled and not running: it starts at its next call (after the kill switch, or before the first start).
    Idle,
    Starting,
    Running,
    Failed(String),
    /// Waiting for the owner's sign-in (section 9.2), with the sentence: nothing starts until he signed in.
    SignIn(String),
}

impl State {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Failed(_) => "failed",
            Self::SignIn(_) => "sign-in",
        }
    }
}

/// A tool as the server lists it now, with its name for the model.
#[derive(Debug, Clone)]
pub struct ToolEntry {
    pub remote: RemoteTool,
    /// `mcp__<server>__<tool>`.
    pub full: String,
    /// What the owner accepts: a hash of the name, the description and the schema.
    pub hash: String,
    /// Why the tool is not offered at all (a name that does not fit).
    pub refused: Option<String>,
}

pub(crate) struct Runtime {
    pub state: State,
    pub tools: Vec<ToolEntry>,
    /// The times of the starts within the window.
    pub starts: VecDeque<Instant>,
    pub client: Option<Arc<Client>>,
    pub pid: u32,
    /// Changes at every start and stop: an event of an older process is ignored.
    pub generation: u64,
    /// Three restarts did not help: nothing is offered and nothing starts until Restart.
    pub blocked: bool,
}

pub struct Server {
    pub name: String,
    pub(crate) rt: Mutex<Runtime>,
    pub(crate) start: tokio::sync::Mutex<()>,
    pub(crate) log: Arc<process::Log>,
    pub(crate) last_stderr: Arc<Mutex<String>>,
}

pub struct Mcp {
    pub(crate) deps: Deps,
    pub(crate) cfg: Mutex<McpConfig>,
    pub(crate) load_error: Mutex<Option<String>>,
    pub(crate) servers: Mutex<HashMap<String, Arc<Server>>>,
    /// Every value of the secret file (and the token part of a header value): removed from every text that leaves this module.
    secret_values: Mutex<Vec<String>>,
    /// The sign-in of servers at an address (section 9).
    pub(crate) oauth: oauth::OAuth,
}

/// The hash the owner's acceptance of a tool is made against.
pub fn tool_hash(t: &RemoteTool) -> String {
    let mut h = Sha256::new();
    for part in [t.name.as_str(), &t.description, &t.input_schema.to_string()] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

impl Mcp {
    /// Read the files. A file that does not parse leaves every server off, and the page says why.
    pub fn new(deps: Deps) -> Arc<Self> {
        let (cfg, error) = match McpConfig::load(&deps.config_path) {
            Ok(cfg) => (cfg, None),
            Err(e) => (McpConfig::default(), Some(e)),
        };
        let oauth = oauth::OAuth::new(deps.oauth_vault.clone(), deps.oauth_http_loopback);
        let mcp = Arc::new(Self { deps, cfg: Mutex::new(cfg), load_error: Mutex::new(error), servers: Mutex::new(HashMap::new()), secret_values: Mutex::new(Vec::new()), oauth });
        mcp.refresh_secrets();
        let names: Vec<String> = mcp.cfg.lock().unwrap().servers.iter().map(|s| s.name.clone()).collect();
        for name in names {
            mcp.make_server(&name);
        }
        mcp
    }

    pub(crate) fn make_server(&self, name: &str) -> Arc<Server> {
        let server = Arc::new(Server {
            name: name.to_string(),
            rt: Mutex::new(Runtime { state: State::Idle, tools: Vec::new(), starts: VecDeque::new(), client: None, pid: 0, generation: 0, blocked: false }),
            start: tokio::sync::Mutex::new(()),
            log: Arc::new(process::Log::new(self.deps.log_dir.join(format!("{name}.log")), self.deps.limits.log_cap)),
            last_stderr: Default::default(),
        });
        self.servers.lock().unwrap().insert(name.to_string(), server.clone());
        server
    }

    pub(crate) fn server(&self, name: &str) -> Option<Arc<Server>> {
        self.servers.lock().unwrap().get(name).cloned()
    }

    pub fn master(&self) -> bool {
        (self.deps.master)()
    }

    pub fn server_config(&self, name: &str) -> Option<ServerConfig> {
        self.cfg.lock().unwrap().server(name).cloned()
    }

    pub(crate) fn save(&self) {
        if let Err(e) = self.cfg.lock().unwrap().save(&self.deps.config_path) {
            tracing::warn!("mcp.json not saved: {e}");
        }
    }

    pub(crate) fn notice(&self, event: AgentEvent) {
        let _ = self.deps.events.send(event);
    }

    /// The state the page shows for a server now.
    pub fn state_of(&self, name: &str) -> State {
        let Some(server) = self.server(name) else { return State::Off };
        let cfg_enabled = self.server_config(name).is_some_and(|c| c.enabled);
        if !cfg_enabled || !self.master() {
            return State::Off;
        }
        let state = server.rt.lock().unwrap().state.clone();
        state
    }

    /// The tools of a server as listed now.
    pub fn listed(&self, name: &str) -> Vec<ToolEntry> {
        self.server(name).map(|s| s.rt.lock().unwrap().tools.clone()).unwrap_or_default()
    }

    /// Read the values of the secret file again (after an add or a remove).
    pub(crate) fn refresh_secrets(&self) {
        let mut found: Vec<String> = Vec::new();
        for server in config::load_secrets(&self.deps.secret_path).into_values() {
            for value in server.env.into_values().chain(server.headers.into_values()) {
                // `Bearer <token>`: the token alone is redacted too.
                if let Some((_, rest)) = value.split_once(' ') {
                    found.push(rest.trim().to_string());
                }
                found.push(value);
            }
        }
        // The value of an argument that a card masks is as secret as one of the secret file.
        for server in &self.cfg.lock().unwrap().servers {
            found.extend(args::shown_args(&server.args).masked);
        }
        found.retain(|v| v.len() >= 4);
        found.sort_by_key(|v| std::cmp::Reverse(v.len()));
        found.dedup();
        *self.secret_values.lock().unwrap() = found;
    }

    /// The daemon's redactor, then every secret value of every server.
    pub fn redact(&self, text: &str) -> String {
        let mut out = match &self.deps.redact {
            Some(f) => f(text),
            None => text.to_string(),
        };
        for value in self.secret_values.lock().unwrap().iter() {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), "<redacted: MCP secret>");
            }
        }
        for value in self.oauth.secret_values() {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), "<redacted: MCP sign-in token>");
            }
        }
        out
    }

    pub fn log_tail(&self, name: &str, n: usize) -> Vec<String> {
        self.server(name).map(|s| s.log.tail(n).into_iter().map(|l| self.redact(&l)).collect()).unwrap_or_default()
    }
}

/// Takes the API token out of a text.
pub type Redactor = Arc<dyn Fn(&str) -> String + Send + Sync>;
