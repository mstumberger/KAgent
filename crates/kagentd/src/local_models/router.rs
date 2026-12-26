//! The llama.cpp router, KAgent's local runtime (local-models.md section 13.4): one `llama-server` in router mode as the daemon's
//! child, started at the first local request (or with the daemon), restarted when the presets change and nothing is in flight, after a
//! crash with a backoff, stopped with TERM and up to 40 s before KILL.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_providers::router::Access;
use serde::Serialize;

use super::llama_args::{self, RouterSpec};
use super::router_presets::PresetRow;
use super::router_proc::{self, Record, NOT_INSTALLED};
use super::router_binary::{self, Binary};
pub use super::router_flight::Hook;
use super::{presets, LocalModels};

/// What a test changes: the binary, the waits, and where the router's HTTP is.
#[derive(Clone)]
pub struct Cfg {
    /// A binary instead of `llama-server` on PATH (tests).
    pub bin: Option<std::path::PathBuf>,
    /// Look for `llama-server` on PATH; off in a test that needs it to be missing.
    pub search_path: bool,
    /// Whether the router is started in a scope of its own (`systemd-run --user --scope`, found through the trusted lookup): the daemon asks
    /// whether it runs under systemd. A test rig gives a function that answers no (a test run under systemd made empty scopes of the owner's
    /// session); the test of the unit path gives one that answers yes and puts a FAKE `systemd-run` on `path_var`.
    pub scoped: fn() -> bool,
    /// Tests: the value of PATH to search instead of the process's own.
    pub path_var: Option<std::ffi::OsString>,
    pub ready_timeout: Duration,
    /// After TERM, how long the router gets before KILL.
    pub stop_wait: Duration,
    /// The pauses before the first, second and third restart after a crash.
    pub backoff: [Duration; 3],
    pub crash_window: Duration,
    /// Tests: the router's HTTP answers here (a loopback fake), not at the port the process was given.
    pub http_base: Option<String>,
    /// Whether the socket listening on the port is held by the child `pid` (section 13.4). Tests whose HTTP is a fake in the test
    /// process put a stand-in here; the daemon always uses `router_trust::port_is_childs`.
    pub prove_port: fn(u32, u16) -> bool,
    /// Tests: the check of the folders above a program stops at this temporary folder (`/tmp` itself is open to everyone). The daemon
    /// walks to `/`.
    pub trust_root: Option<std::path::PathBuf>,
    /// A restart for changed presets waits for the requests in flight at most this long; then new requests wait at the gate.
    pub restart_bound: Duration,
    /// How long a request waits at the gate before it ends with an error.
    pub gate_wait: Duration,
}

impl Default for Cfg {
    fn default() -> Self {
        Self { bin: None, search_path: true, scoped: crate::appwin::scope::under_systemd, path_var: None, ready_timeout: Duration::from_secs(30), stop_wait: Duration::from_secs(40), backoff: [Duration::from_secs(2), Duration::from_secs(10), Duration::from_secs(30)], crash_window: Duration::from_secs(600), http_base: None, prove_port: super::router_trust::port_is_childs, trust_root: None, restart_bound: Duration::from_secs(120), gate_wait: Duration::from_secs(300) }
    }
}

/// At most this many restarts after crashes inside `crash_window`.
pub const MAX_RESTARTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RState {
    NotInstalled,
    #[default]
    Stopped,
    Starting,
    Running,
    Failed,
}

pub(crate) struct Proc {
    pub pid: u32,
    pub port: u16,
    stderr: Arc<Mutex<String>>,
    exited: Arc<AtomicBool>,
    /// Set the moment the process is reaped, before its last words are read: its address is not handed out from then on.
    dead: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
}

impl St {
    pub(crate) fn clear_pending(&mut self) {
        self.pending_restart = false;
        self.pending_since = None;
    }

    pub(crate) fn mark_pending(&mut self) {
        self.pending_restart = true;
        self.pending_since.get_or_insert_with(Instant::now);
    }
}

#[derive(Default)]
pub(crate) struct St {
    pub state: RState,
    pub proc: Option<Proc>,
    pub error: Option<String>,
    pub skipped: Vec<String>,
    pub crashes: Vec<Instant>,
    pub in_flight: usize,
    pub pending_restart: bool,
    /// When the waiting restart was asked for (`Cfg::restart_bound` counts from here).
    pub pending_since: Option<Instant>,
    pub(crate) presets_text: String,
    pub rows: Vec<PresetRow>,
    key: Option<String>,
    /// The daemon is stopping: nothing starts again.
    pub(crate) shut: bool,
}

/// The one router of this daemon.
#[derive(Default)]
pub struct Router {
    pub(crate) st: Mutex<St>,
    /// One start (or restart) at a time.
    pub(crate) starting: tokio::sync::Mutex<()>,
    /// Woken when a waiting restart is done (or dropped): the requests held at the gate go on.
    pub(crate) gate: tokio::sync::Notify,
}

impl LocalModels {
    /// Where the router's HTTP answers for a process on `port`.
    pub(crate) fn router_base(&self, port: u16) -> String {
        self.router_cfg.http_base.clone().unwrap_or_else(|| format!("http://127.0.0.1:{port}"))
    }

    /// The router's address and key while it runs.
    pub(crate) fn router_access(&self) -> Option<Access> {
        let st = self.router.st.lock().unwrap();
        match (&st.proc, &st.key, st.state) {
            (Some(p), Some(k), RState::Running) if !p.dead.load(Ordering::SeqCst) => Some(Access { base_url: format!("{}/v1", self.router_base(p.port)), key: k.clone() }),
            _ => None,
        }
    }

    /// The router runs and answers here: started when it does not (the first local request, a Load, or the daemon's start). The models
    /// folder is asked at EVERY call, also while the router runs: a folder that is not ready (unmounted, another disk at its path, not
    /// the pinned folder) stops KAgent's own router and answers the folder's sentence (models-folder.md section 2), so no idle model is
    /// loaded again from whatever is at the path now.
    pub async fn ensure_router(self: &Arc<Self>) -> Result<Access, String> {
        let _one = self.router.starting.lock().await;
        if let Err(u) = self.models_root_to_write() {
            self.stop_for_folder(&u.to_string()).await;
            return Err(u.to_string());
        }
        if let Some(a) = self.router_access() {
            return Ok(a);
        }
        {
            let mut st = self.router.st.lock().unwrap();
            if st.shut {
                return Err("the daemon is stopping".into());
            }
            // A failed router is tried again from the start at the next request or Load.
            if st.state == RState::Failed && st.proc.is_none() {
                st.crashes.clear();
            }
        }
        self.start_router().await
    }

    /// Start the router (the caller holds `starting`).
    pub(crate) async fn start_router(self: &Arc<Self>) -> Result<Access, String> {
        let fail = |me: &Self, state: RState, why: String| {
            let mut st = me.router.st.lock().unwrap();
            st.state = state;
            st.error = Some(why.clone());
            drop(st);
            me.emit_pulls();
            Err(why)
        };
        let bin = match self.llama_lookup() {
            Binary::Found(b) => b,
            Binary::Refused { why, .. } => return fail(self, RState::Failed, why),
            Binary::Missing => return fail(self, RState::NotInstalled, NOT_INSTALLED.into()),
        };
        // No model is loaded from anywhere but a ready models folder (models-folder.md section 2); the default ~/models is made here.
        if let Err(u) = self.models_root_to_write() {
            return fail(self, RState::Failed, u.to_string());
        }
        let have = llama_args::probe(&self.llama_help(&bin).await);
        let built = self.build_presets(&bin, &have).await;
        let written = presets::write(&built.presets, &have);
        let dir = self.router_dir();
        let prepared = (|| -> std::io::Result<String> {
            std::fs::create_dir_all(&dir)?;
            std::fs::create_dir_all(self.cache_dir())?;
            super::router_env::ready_no_cache(&self.no_cache_dir()).map_err(std::io::Error::other)?;
            super::router_env::ready_xdg(&self.xdg_cache_dir()).map_err(std::io::Error::other)?;
            kagent_core::atomic::write_with(&self.presets_file(), written.text.as_bytes(), kagent_core::atomic::Options::PRIVATE)?;
            router_proc::new_key(&self.key_file())
        })();
        let key = match prepared {
            Ok(k) => k,
            Err(e) => return fail(self, RState::Failed, format!("the router's files could not be written: {e}")),
        };
        let port = match router_proc::free_port() {
            Ok(p) => p,
            Err(e) => return fail(self, RState::Failed, format!("no free port on loopback ({e})")),
        };
        let idle = Duration::from_secs(60 * u64::from(self.settings.read().unwrap().models_config().idle_minutes));
        let (presets_path, key_path, cache) = (self.presets_file(), self.key_file(), self.cache_dir());
        let spec = RouterSpec { presets: &presets_path, port, key_file: &key_path, sleep_secs: Self::idle_limit(idle).as_secs(), cache_dir: &cache };
        let args = match llama_args::router_args(&spec, &have) {
            Ok(a) => a,
            Err(e) => return fail(self, RState::Failed, e),
        };
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        // The wrapper comes through the same trusted lookup as the binary; without a trusted one the router runs without a scope, as it
        // does when systemd-run is not installed (local-models.md section 13.1).
        // A test never uses the real wrapper: its rig sets `scoped` to say no (see `Cfg::scoped`).
        let systemd_run = if (self.router_cfg.scoped)() {
            match router_binary::find_binary("systemd-run", None, true, self.router_cfg.path_var.clone().or_else(|| std::env::var_os("PATH")), &router_binary::Owner::of_this_process(), self.router_cfg.trust_root.as_deref()) {
                Binary::Found(p) => Some(p),
                Binary::Refused { why, .. } => {
                    tracing::warn!("the llama.cpp router starts without its own scope: {why}");
                    None
                }
                Binary::Missing => None,
            }
        } else {
            None
        };
        let argv = crate::coders::env::command(&bin.display().to_string(), &args.args, false, &shell, systemd_run.as_deref().map(|p| (p, "KAgent llama.cpp router")));
        // No cache of the user's: every cache variable points at the empty folder, `XDG_CACHE_HOME` at a second one (models-folder.md section 3).
        let env = super::router_env::router_env(std::env::vars(), &self.no_cache_dir(), &self.xdg_cache_dir());
        // The router runs in the folder of the program itself (a build that was just checked), never in a folder a third party could put a
        // library in: ggml loads backends from the current folder too (13F.7, 13F.12 condition 3).
        let cwd = bin.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| dir.clone());
        let mut child = match crate::coders::runner::spawn(&argv, &env, &cwd) {
            Ok(c) => c,
            Err(e) => return fail(self, RState::Failed, format!("llama-server could not be started ({e})")),
        };
        let pid = child.id().unwrap_or(0);
        drop(child.stdin.take());
        let stderr = Arc::new(Mutex::new(String::new()));
        let err_pipe = router_proc::drain(child.stderr.take(), Some(stderr.clone()));
        router_proc::drain(child.stdout.take(), None);
        let exited = Arc::new(AtomicBool::new(false));
        let dead = Arc::new(AtomicBool::new(false));
        self.write_record(Some(&Record { pid, port }));
        // The process is recorded before its exit is watched: an exit at once is still a crash of this process.
        {
            let mut st = self.router.st.lock().unwrap();
            st.state = RState::Starting;
            st.proc = Some(Proc { pid, port, stderr: stderr.clone(), exited: exited.clone(), dead: dead.clone(), stopping: Arc::new(AtomicBool::new(false)) });
            st.error = None;
            st.skipped = args.skipped.into_iter().chain(written.skipped).chain(built.notes).collect();
            st.presets_text = written.text;
            st.rows = built.rows.clone();
            st.key = Some(key.clone());
            // These presets are the new ones: a restart that waited for them is done (a crash restart too).
            st.clear_pending();
        }
        self.router.gate.notify_waiters();
        {
            let (exited, dead, me) = (exited.clone(), dead.clone(), Arc::downgrade(self));
            tokio::spawn(async move {
                let _ = child.wait().await;
                // A model process that inherited stderr can keep the pipe open: the address goes now, not after the drain.
                dead.store(true, Ordering::SeqCst);
                // Its last words are read to the end before they are reported.
                if let Some(h) = err_pipe {
                    let _ = tokio::time::timeout(Duration::from_secs(2), h).await;
                }
                exited.store(true, Ordering::SeqCst);
                if let Some(me) = me.upgrade() {
                    me.router_exited(pid);
                }
            });
        }
        self.emit_pulls();

        let base = self.router_base(port);
        let end = Instant::now() + self.router_cfg.ready_timeout;
        loop {
            if exited.load(Ordering::SeqCst) {
                let why = format!("llama-server ended before it was ready: {}", router_proc::last_line(&stderr.lock().unwrap(), &key));
                tracing::warn!("{why}");
                return Err(why);
            }
            if health(&base).await {
                break;
            }
            if Instant::now() > end {
                self.stop_router().await;
                return fail(self, RState::Failed, format!("llama-server did not answer in {} s", self.router_cfg.ready_timeout.as_secs()));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        // The port was free when chosen, but another program could have taken it before the child did: the key goes nowhere until
        // the listening socket is proven to be the child's.
        if !(self.router_cfg.prove_port)(pid, port) {
            self.stop_router().await;
            return fail(self, RState::Failed, format!("another program answers on port {port}: the router was stopped and its key was not used"));
        }
        let rows: Vec<kagent_providers::store::RouterModel> = built.rows.iter().map(|r| kagent_providers::store::RouterModel { id: r.id.clone(), roles: r.roles.iter().map(|s| s.to_string()).collect(), context: r.ctx }).collect();
        if let Err(e) = self.providers.put_kagent_router(&rows) {
            tracing::warn!("the router runs but its provider could not be written: {e:#}");
        }
        {
            let mut st = self.router.st.lock().unwrap();
            // It may have ended right after it answered: then it is the crash path's, not running.
            if !st.proc.as_ref().is_some_and(|p| p.pid == pid && !p.exited.load(Ordering::SeqCst)) {
                return Err("llama-server ended right after it started".into());
            }
            st.state = RState::Running;
        }
        self.emit_pulls();
        Ok(Access { base_url: format!("{base}/v1"), key })
    }

    /// The process ended. Not stopped by KAgent: a crash, restarted after a pause, at most `MAX_RESTARTS` times in `crash_window`.
    fn router_exited(self: &Arc<Self>, pid: u32) {
        let pause = {
            let mut st = self.router.st.lock().unwrap();
            let Some(p) = st.proc.as_ref().filter(|p| p.pid == pid) else { return };
            if p.stopping.load(Ordering::SeqCst) {
                return;
            }
            let line = router_proc::last_line(&p.stderr.lock().unwrap(), st.key.as_deref().unwrap_or(""));
            st.proc = None;
            let now = Instant::now();
            let window = self.router_cfg.crash_window;
            st.crashes.retain(|t| now.duration_since(*t) < window);
            st.crashes.push(now);
            let n = st.crashes.len();
            st.state = RState::Failed;
            if n > MAX_RESTARTS || st.shut {
                st.error = Some(format!("llama-server ended {n} times in {} minutes: {line}", window.as_secs() / 60));
                None
            } else {
                st.error = Some(format!("llama-server ended: {line}; starting it again"));
                Some(self.router_cfg.backoff[n - 1])
            }
        };
        self.write_record(None);
        self.emit_pulls();
        tracing::warn!("the llama.cpp router (pid {pid}) ended by itself");
        let Some(pause) = pause else { return };
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(pause).await;
            let _one = me.router.starting.lock().await;
            let again = {
                let st = me.router.st.lock().unwrap();
                st.proc.is_none() && st.state == RState::Failed && !st.shut
            };
            if again {
                let _ = me.start_router().await;
            }
        });
    }

    /// TERM, up to `stop_wait`, then KILL; the record goes. Nothing when it does not run.
    pub async fn stop_router(&self) {
        let p = {
            let mut st = self.router.st.lock().unwrap();
            st.state = RState::Stopped;
            // A stopped router never starts again by itself: a waiting restart ends here.
            st.clear_pending();
            st.proc.take()
        };
        self.router.gate.notify_waiters();
        let Some(p) = p else { return };
        p.stopping.store(true, Ordering::SeqCst);
        if !p.exited.load(Ordering::SeqCst) && !router_proc::stop_group(p.pid, self.router_cfg.stop_wait).await {
            tracing::warn!("the llama.cpp router (pid {}) did not end in {} s after TERM: killed", p.pid, self.router_cfg.stop_wait.as_secs());
        }
        self.write_record(None);
        self.emit_pulls();
    }

    /// The idle time before a model sleeps: the setting, at most a minute on battery (footprint.md section 7.3).
    pub fn idle_limit(setting: Duration) -> Duration {
        if kagent_core::power::allow(kagent_core::power::Consumer::LocalModels) { setting } else { setting.min(Self::BATTERY_IDLE) }
    }

    /// A model of the router sleeps after this long idle on battery.
    pub const BATTERY_IDLE: Duration = Duration::from_secs(60);

    /// The daemon is stopping: nothing starts again, the router is stopped.
    pub async fn shutdown(&self) {
        self.router.st.lock().unwrap().shut = true;
        self.stop_router().await;
    }
}

/// `GET /health` answers 200: the router is up (never that a model is ready, observed).
async fn health(base: &str) -> bool {
    let c = reqwest::Client::builder().timeout(Duration::from_secs(2)).build().unwrap_or_default();
    c.get(format!("{base}/health")).send().await.is_ok_and(|r| r.status().is_success())
}
