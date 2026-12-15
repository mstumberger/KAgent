//! Coding agents (coders.md): the daemon's side of `coder_run` and of the `coder` steps of a workflow. One runner for every tool
//! (`runner.rs`: process, limits, records) and one thin adapter per tool (`claude.rs`, `agy.rs`, `opencode.rs`, `codex.rs`: command, stream,
//! permission profile). The core never starts a process: it calls the `CoderLauncher` this module implements.

pub mod adapter;
mod adapters;
mod agy;
mod claude;
mod opencode;
pub mod env;
mod codex;
mod feed;
pub mod folder;
mod lines;
pub mod owner;
pub mod owner_http;
pub mod http;
pub mod probe;
mod profiles;
mod recovery;
pub mod runner;
pub mod settings;
mod test_run;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::{Duration, Instant};

use kagent_core::agent::children::{CoderJob, CoderLauncher, CoderProfile, CoderTool};
use kagent_core::agent::Agent;
use tokio_util::sync::CancellationToken;

pub use feed::Redact;
pub use settings::CodersSection;

use crate::settings::Settings;

/// A run that is going on: its cancel, and the pid of its process group.
#[derive(Default)]
pub(crate) struct Live {
    pub cancel: CancellationToken,
    pub pid: AtomicU32,
}

/// A probe is believed for this long (a start does not run the tool's help every time).
const PROBE_TTL: Duration = Duration::from_secs(30);

pub struct Coders {
    settings: Arc<RwLock<Settings>>,
    pub(crate) config: PathBuf,
    pub(crate) data: PathBuf,
    home: PathBuf,
    pub(crate) redact: Redact,
    agent: OnceLock<Weak<Agent>>,
    me: Weak<Coders>,
    /// One adapter per tool, in the order the page lists them (`adapters.rs`).
    adapters: RwLock<Vec<Arc<dyn adapter::Adapter>>>,
    /// The owner's profiles (`owner.rs`).
    pub owner: owner::Store,
    pub(crate) runs: Mutex<HashMap<String, Arc<Live>>>,
    starts: Mutex<VecDeque<Instant>>,
    probes: Mutex<HashMap<(CoderTool, String), (Instant, probe::ToolState)>>,
    #[cfg(test)]
    /// A test fires a run's timeout itself (no clock): the run waits on this instead of its deadline.
    pub(crate) timeout_now: Mutex<Option<Arc<tokio::sync::Notify>>>,
}

impl Coders {
    pub fn new(settings: Arc<RwLock<Settings>>, config: PathBuf, data: PathBuf, redact: Redact) -> Arc<Self> {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into());
        let coders = Arc::new_cyclic(|me| Self { owner: owner::Store::new(config.join("coders")), settings, config, data, home, redact, agent: OnceLock::new(), me: me.clone(), adapters: RwLock::new(Vec::new()), runs: Mutex::new(HashMap::new()), starts: Mutex::new(VecDeque::new()), probes: Mutex::new(HashMap::new()), #[cfg(test)] timeout_now: Mutex::new(None) });
        adapters::register_all(&coders);
        coders
    }

    /// Add the adapter of a tool (the daemon's `adapters.rs`; a test registers a fake one).
    pub fn register(&self, adapter: Arc<dyn adapter::Adapter>) {
        let mut all = self.adapters.write().unwrap();
        match all.iter().position(|a| a.tool() == adapter.tool()) {
            Some(i) => all[i] = adapter,
            None => all.push(adapter),
        }
    }

    pub(crate) fn adapter(&self, tool: CoderTool) -> Option<Arc<dyn adapter::Adapter>> {
        self.adapters.read().unwrap().iter().find(|a| a.tool() == tool).cloned()
    }

    pub(crate) fn tool_ids(&self) -> Vec<CoderTool> {
        self.tools()
    }

    fn tools(&self) -> Vec<CoderTool> {
        self.adapters.read().unwrap().iter().map(|a| a.tool()).collect()
    }

    /// Once the agent exists: it starts runs through this service.
    pub fn attach(self: &Arc<Self>, agent: &Arc<Agent>) {
        let _ = self.agent.set(Arc::downgrade(agent));
        agent.set_coder_launcher(self.clone());
    }

    /// The names of the shipped profiles (the owner's cannot take them).
    pub fn shipped_names(&self) -> Vec<String> {
        profiles::builtin(&self.tools()).into_iter().map(|p| p.name).collect()
    }

    /// The owner's profile of this name, as the files say now.
    pub(crate) fn owner_profile(&self, name: &str) -> Option<owner::OwnerProfile> {
        self.owner.load(&self.shipped_names()).profiles.iter().find(|p| p.name == name).cloned()
    }

    fn self_arc(&self) -> Option<Arc<Coders>> {
        self.me.upgrade()
    }

    pub(crate) fn agent(&self) -> Option<Arc<Agent>> {
        self.agent.get().and_then(Weak::upgrade)
    }

    pub(crate) fn settings(&self) -> CodersSection {
        let mut cfg = self.settings.read().unwrap().coders_config();
        // A test daemon (`scripts/daemon_lib.py`) never finds the owner's real coding agents on PATH: a ready ticket's plan run
        // (factory.md section 5) would start the real program on his subscription. Debug builds only (`seams.rs`).
        if let Some(fake) = crate::seams::seam("KAGENT_FAKE_CODER_BIN").filter(|p| p.starts_with('/')) {
            for binary in [&mut cfg.claude_binary, &mut cfg.agy_binary, &mut cfg.opencode_binary, &mut cfg.codex_binary] {
                if binary.is_empty() {
                    *binary = fake.clone();
                }
            }
        }
        cfg
    }

    /// How long a run may go on (`coders.timeoutMin`).
    pub(crate) fn timeout(&self) -> Duration {
        Duration::from_secs(u64::from(self.settings().timeout_min) * 60)
    }

    fn projects(&self) -> Vec<PathBuf> {
        let roots = self.settings.read().unwrap().desktop_prefs().project_roots;
        kagent_core::tools::xdg::projects(&roots)
    }

    /// The state of one tool; `fresh` runs its version and help again.
    pub fn tool_state(&self, tool: CoderTool, fresh: bool) -> probe::ToolState {
        let binary = self.settings().binary(tool).to_string();
        let key = (tool, binary.clone());
        if !fresh {
            if let Some((at, state)) = self.probes.lock().unwrap().get(&key) {
                if at.elapsed() < PROBE_TTL {
                    return state.clone();
                }
            }
        }
        let Some(adapter) = self.adapter(tool) else {
            return probe::ToolState { tool: tool.id().into(), label: tool.label().into(), state: probe::State::NotSupported, installed: false, path: None, version: None, install_link: None, reason: Some("this build has no adapter for it".into()) };
        };
        let state = probe::probe(adapter.as_ref(), &binary);
        self.probes.lock().unwrap().insert(key, (Instant::now(), state.clone()));
        state
    }

    /// Every tool of the page, in the order the adapters are registered.
    pub fn tool_states(&self, fresh: bool) -> Vec<probe::ToolState> {
        self.tools().iter().map(|t| self.tool_state(*t, fresh)).collect()
    }

    /// Daemon exit: every running run gets TERM, then KILL after two seconds.
    pub async fn shutdown(&self) {
        let live: Vec<(String, Arc<Live>)> = self.runs.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (_, run) in &live {
            run.cancel.cancel();
            let pid = run.pid.load(Ordering::SeqCst);
            if pid != 0 {
                kagent_core::tools::exec::kill_group(pid, "TERM");
            }
        }
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && live.iter().any(|(_, r)| r.pid.load(Ordering::SeqCst) != 0 && kagent_core::tools::exec::group_alive(r.pid.load(Ordering::SeqCst))) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        for (id, run) in live {
            let pid = run.pid.load(Ordering::SeqCst);
            if pid != 0 {
                kagent_core::tools::exec::kill_group(pid, "KILL");
            }
            let _ = std::fs::remove_file(runner::record_path(&self.data, &id));
        }
    }
}

fn path_form(wanted: &str) -> bool {
    wanted.starts_with('/') || wanted.starts_with("~/")
}

impl CoderLauncher for Coders {
    fn profiles(&self) -> Vec<CoderProfile> {
        let mut all = profiles::builtin(&self.tools());
        let shipped: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
        let tools = self.tools();
        all.extend(self.owner.load(&shipped).profiles.iter().filter(|p| tools.contains(&p.tool)).map(owner::OwnerProfile::as_profile));
        all
    }

    fn default_profile(&self) -> String {
        self.settings().default_profile
    }

    fn resolve_project(&self, wanted: &str, session: Option<&Path>) -> Result<PathBuf, String> {
        let (projects, wanted) = (self.projects(), wanted.trim());
        let own = [self.config.clone(), self.data.clone()];
        let known = |p: &Path| std::fs::canonicalize(p).ok().filter(|c| projects.iter().any(|k| std::fs::canonicalize(k).ok().as_ref() == Some(c)));
        let names = || projects.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).take(30).collect::<Vec<_>>().join(", ");
        let folder = if wanted.is_empty() {
            let from = session.and_then(known).ok_or_else(|| format!("name the project: {}", names()))?;
            from
        } else if path_form(wanted) {
            kagent_core::tools::xdg::expand(wanted)
        } else {
            kagent_core::tools::xdg::find_project(&projects, wanted).ok_or_else(|| format!("no project '{wanted}': the projects are {}", names()))?
        };
        folder::check(&folder, &self.home, &own)
    }

    fn outside_projects(&self, wanted: &str) -> bool {
        let wanted = wanted.trim();
        if !path_form(wanted) {
            return false;
        }
        let projects = self.projects();
        let Ok(canonical) = std::fs::canonicalize(kagent_core::tools::xdg::expand(wanted)) else { return true };
        !projects.iter().any(|k| std::fs::canonicalize(k).ok().as_ref() == Some(&canonical))
    }

    fn available(&self, profile: &CoderProfile) -> Result<(), String> {
        self.tool_state(profile.tool, false).refusal().map_or(Ok(()), Err)
    }

    fn admit(&self, profile: &CoderProfile) -> Result<(), String> {
        self.available(profile)?;
        let cap = self.settings().launches_per_minute as usize;
        let mut starts = self.starts.lock().unwrap();
        while starts.front().is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
            starts.pop_front();
        }
        if starts.len() >= cap {
            return Err(format!("{cap} coder runs started in the last minute (coders.launchesPerMinute): wait a little"));
        }
        starts.push_back(Instant::now());
        Ok(())
    }

    fn start(&self, job: CoderJob) -> Result<(), String> {
        let me = self.self_arc().ok_or("coding agents are not available in this process")?;
        // Again where the process starts (routes.md section 12.1): a rule set since the run was admitted applies to it.
        if let Some(why) = self.agent.get().and_then(|a| a.upgrade()).and_then(|a| a.rule_refuses_coder(&job.project.to_string_lossy(), &job.profile.name)) {
            return Err(why);
        }
        tokio::spawn(runner::run(me, job));
        Ok(())
    }

    fn stop(&self, id: &str) {
        if let Some(live) = self.runs.lock().unwrap().get(id) {
            live.cancel.cancel();
        }
    }
}

#[cfg(test)]
mod owner_tests;
#[cfg(test)]
mod tests;
