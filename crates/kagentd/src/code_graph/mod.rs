//! The code graph (mcp-client.md section 10): coograph's code-graph server, started by the daemon with the working folder of a
//! conversation's project, one process per project, stopped when idle. Security work: it is a third-party program; its command line is
//! fixed (`setup.rs`), a project whose tree has a link out of it is refused (`walk.rs`), indexing needs the owner's yes once per project
//! (`query.rs`), only its read tools reach a model (`tools.rs`) and what it answers is untrusted data.

pub mod git;
mod query;
pub mod route;
mod server;
pub mod setup;
pub mod store;
pub mod tools;
pub mod walk;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_flow;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::mcp_client::{process, session::Client};
use setup::{CodeGraphSection, Ready};

/// The server's name in tool names and texts: `mcp__code-graph__<tool>`. Reserved: no entry of `mcp.json` may take it.
pub const SERVER_NAME: &str = "code-graph";
/// The tools a model may call.
pub const READ_TOOLS: [&str; 7] = ["get_minimal_context", "query_graph", "get_impact_radius", "get_review_context", "detect_changes", "graph_stats", "find_large_functions"];
/// The daemon's own tools of the server: never declared, never run for a model.
pub const MAINTENANCE: [&str; 3] = ["build_graph", "update_graph", "visualize_graph"];

/// The limits of the code graph (a test shortens them).
#[derive(Debug, Clone)]
pub struct Limits {
    pub init: Duration,
    pub call: Duration,
    /// `build_graph` and `update_graph`.
    pub build: Duration,
    /// A server that answered nothing this long is ended.
    pub idle: Duration,
    /// At most one walk of a project this often.
    pub scan_gap: Duration,
    pub max_entries: usize,
    pub max_line: usize,
    pub result_chars: usize,
    /// At most this many starts of one project's server within `window`.
    pub max_starts: usize,
    pub window: Duration,
    pub log_cap: u64,
    /// How long the check of the setting, the checkout and `uv` is reused.
    pub ready_ttl: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            init: Duration::from_secs(20),
            call: Duration::from_secs(60),
            build: Duration::from_secs(300),
            idle: Duration::from_secs(600),
            scan_gap: Duration::from_secs(2),
            max_entries: 100_000,
            max_line: 4 * 1024 * 1024,
            result_chars: 100_000,
            max_starts: 3,
            window: Duration::from_secs(600),
            log_cap: 256 * 1024,
            ready_ttl: Duration::from_secs(2),
        }
    }
}

/// Who asks the owner "Index this project?" (the card; a fake in tests).
#[async_trait]
pub trait Asker: Send + Sync {
    async fn ask(&self, session_id: &str, folder: &str, cancel: &CancellationToken) -> bool;
}

pub struct Deps {
    pub settings: Arc<dyn Fn() -> CodeGraphSection + Send + Sync>,
    /// `<data>`: the approvals are `<data>/code-graph.json`.
    pub data_dir: PathBuf,
    /// `<data>/mcp-logs`: stderr of every code-graph server goes to `code-graph.log`.
    pub log_dir: PathBuf,
    /// Read only through the allow list (and for `PATH`).
    pub daemon_env: Vec<(String, String)>,
    pub systemd_run: Option<PathBuf>,
    pub events: broadcast::Sender<AgentEvent>,
    pub redact: Option<Redactor>,
    /// KAgent's `<config>` and `<data>`: never a project (the attach check).
    pub own_dirs: (PathBuf, PathBuf),
    pub limits: Limits,
}

/// One project's server and what is known of the project.
#[derive(Default)]
pub(crate) struct Rt {
    pub client: Option<Arc<Client>>,
    pub pid: u32,
    pub generation: u64,
    pub last_used: Option<Instant>,
    pub starts: VecDeque<Instant>,
    pub failed: Option<String>,
    /// Why the project is refused (a link out, the cap, a bigger repository), from the last walk.
    pub refused: Option<String>,
    /// The owner said no to indexing (until the daemon stops).
    pub declined: bool,
    pub last_scan: Option<Instant>,
    /// Something the owner does by hand (the exclude line of a worktree).
    pub note: Option<String>,
    /// The refusal the owner was told about, so it is said once.
    pub told: Option<String>,
}

pub(crate) struct Proj {
    /// One approval, one start and one query at a time per project.
    pub gate: tokio::sync::Mutex<()>,
    pub rt: Mutex<Rt>,
}

pub struct CodeGraph {
    pub(crate) deps: Deps,
    pub(crate) store: store::Store,
    pub(crate) projects: Mutex<HashMap<PathBuf, Arc<Proj>>>,
    asker: OnceLock<Arc<dyn Asker>>,
    agent: OnceLock<std::sync::Weak<kagent_core::agent::Agent>>,
    pub(crate) log: Arc<process::Log>,
    pub(crate) last_stderr: Arc<Mutex<String>>,
    ready_cache: Mutex<Option<(Instant, Result<Ready, String>)>>,
}

impl CodeGraph {
    pub fn new(deps: Deps) -> Arc<Self> {
        let store = store::Store::load(deps.data_dir.join("code-graph.json"));
        let log = Arc::new(process::Log::new(deps.log_dir.join("code-graph.log"), deps.limits.log_cap));
        Arc::new(Self { deps, store, projects: Mutex::new(HashMap::new()), asker: OnceLock::new(), agent: OnceLock::new(), log, last_stderr: Default::default(), ready_cache: Mutex::new(None) })
    }

    /// Who raises the card (set once, after the agent exists).
    pub fn set_asker(&self, asker: Arc<dyn Asker>) {
        let _ = self.asker.set(asker);
    }

    pub(crate) fn asker(&self) -> Option<Arc<dyn Asker>> {
        self.asker.get().cloned()
    }

    pub(crate) fn agent_slot(&self) -> &OnceLock<std::sync::Weak<kagent_core::agent::Agent>> {
        &self.agent
    }

    /// The agent the tools read a session's folder from (`attach`).
    pub(crate) fn agent(&self) -> Option<Arc<kagent_core::agent::Agent>> {
        self.agent.get().and_then(std::sync::Weak::upgrade)
    }

    pub fn section(&self) -> CodeGraphSection {
        (self.deps.settings)()
    }

    /// The feature can run now (on, a valid checkout, `uv` found), or why not; reused for `ready_ttl`.
    pub fn ready(&self) -> Result<Ready, String> {
        let mut cache = self.ready_cache.lock().unwrap();
        if let Some((at, value)) = cache.as_ref() {
            if at.elapsed() < self.deps.limits.ready_ttl {
                return value.clone();
            }
        }
        let value = setup::ready(&self.section(), &self.deps.daemon_env);
        *cache = Some((Instant::now(), value.clone()));
        value
    }

    /// Whether the read tools are offered to a session in `project` (section 10.6): ready, a project, not refused as far as is known,
    /// and approved unless the turn is attended.
    pub fn offered(&self, project: Option<&str>, unattended: bool) -> bool {
        let Some(project) = project.filter(|p| !p.trim().is_empty()) else { return false };
        if self.ready().is_err() {
            return false;
        }
        let refused = self.projects.lock().unwrap().get(Path::new(project)).is_some_and(|p| p.rt.lock().unwrap().refused.is_some());
        !refused && (!unattended || self.store.get(project).is_some())
    }

    pub(crate) fn proj(&self, folder: &Path) -> Arc<Proj> {
        self.projects.lock().unwrap().entry(folder.to_path_buf()).or_insert_with(|| Arc::new(Proj { gate: tokio::sync::Mutex::new(()), rt: Mutex::new(Rt::default()) })).clone()
    }

    pub(crate) fn redact(&self, text: &str) -> String {
        match &self.deps.redact {
            Some(f) => f(text),
            None => text.to_string(),
        }
    }

    pub(crate) fn notice(&self, folder: &Path, level: &str, text: String) {
        let _ = self.deps.events.send(AgentEvent::keyed_notice(level, self.redact(&text), format!("code-graph:{}", folder.display())));
    }

    /// `GET /api/code-graph`: the switch, the checkout, `uv`, and the state of every project known now or approved before.
    pub fn view(&self) -> Value {
        let section = self.section();
        let uv = setup::find_uv(&self.deps.daemon_env).map(|p| p.display().to_string());
        let checkout_error = (!section.checkout.is_empty() || section.enabled).then(|| setup::check_checkout(&section.checkout).err()).flatten();
        let approved = self.store.all();
        let mut folders: Vec<PathBuf> = approved.keys().map(PathBuf::from).collect();
        for f in self.projects.lock().unwrap().keys() {
            if !folders.contains(f) {
                folders.push(f.clone());
            }
        }
        folders.sort();
        let projects: Vec<Value> = folders
            .iter()
            .map(|f| {
                let proj = self.projects.lock().unwrap().get(f).cloned();
                let rt = proj.as_ref().map(|p| {
                    let rt = p.rt.lock().unwrap();
                    (rt.refused.clone(), rt.failed.clone(), rt.declined, rt.client.is_some(), rt.note.clone())
                });
                let (refused, failed, declined, running, note) = rt.unwrap_or_default();
                let state = match (refused.is_some(), failed.is_some()) {
                    (true, _) if refused.as_deref().is_some_and(|r| r.starts_with("link outside")) => "link outside",
                    (true, _) => "refused",
                    (_, true) => "failed",
                    _ if declined => "declined",
                    _ if !approved.contains_key(&f.display().to_string()) => "not approved",
                    _ if running => "running",
                    _ => "indexed",
                };
                let note = refused.or(failed).or(note).map(|n| self.redact(&n));
                json!({"folder": f.display().to_string(), "state": state, "note": note})
            })
            .collect();
        json!({"enabled": section.enabled, "checkout": section.checkout, "allowLinks": section.allow_links, "uv": uv, "checkoutError": checkout_error, "projects": projects})
    }
}

/// Takes the API token out of a text.
type Redactor = Arc<dyn Fn(&str) -> String + Send + Sync>;
