//! The llama.cpp router, KAgent's local runtime (local-models.md section 13.4): one `llama-server` in router mode as the daemon's
//! child, started at the first local request (or with the daemon), restarted when the presets change and nothing is in flight, after a
//! crash with a backoff, stopped with TERM and up to 40 s before KILL.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use kagent_providers::router::{Access, InFlight};
use serde::Serialize;

use super::llama_args::{self, RouterSpec};
use super::router_presets::PresetRow;
use super::router_proc::{self, Record, NOT_INSTALLED};
use super::router_trust::Binary;
use super::{presets, LocalModels};

/// What a test changes: the binary, the waits, and where the router's HTTP is.
#[derive(Clone)]
pub struct Cfg {
    /// A binary instead of `llama-server` on PATH (tests).
    pub bin: Option<std::path::PathBuf>,
    /// Look for `llama-server` on PATH; off in a test that needs it to be missing.
    pub search_path: bool,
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
}

impl Default for Cfg {
    fn default() -> Self {
        Self { bin: None, search_path: true, ready_timeout: Duration::from_secs(30), stop_wait: Duration::from_secs(40), backoff: [Duration::from_secs(2), Duration::from_secs(10), Duration::from_secs(30)], crash_window: Duration::from_secs(600), http_base: None, prove_port: super::router_trust::port_is_childs }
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
    stopping: Arc<AtomicBool>,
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
    presets_text: String,
    pub rows: Vec<PresetRow>,
    key: Option<String>,
    /// The daemon is stopping: nothing starts again.
    shut: bool,
}

/// The one router of this daemon.
#[derive(Default)]
pub struct Router {
    pub(crate) st: Mutex<St>,
    /// One start (or restart) at a time.
    starting: tokio::sync::Mutex<()>,
}

/// A request to the router is in flight while this lives.
pub(crate) struct Flight(Weak<LocalModels>);

impl Drop for Flight {
    fn drop(&mut self) {
        let Some(lm) = self.0.upgrade() else { return };
        let restart = {
            let mut st = lm.router.st.lock().unwrap();
            st.in_flight = st.in_flight.saturating_sub(1);
            let due = st.in_flight == 0 && st.pending_restart;
            if due {
                st.pending_restart = false;
            }
            due
        };
        if let (true, Ok(rt)) = (restart, tokio::runtime::Handle::try_current()) {
            rt.spawn(async move { lm.restart_router().await });
        }
    }
}

/// The provider layer's way to KAgent's router (`kagent_providers::router::LocalRouter`), set on the store at startup.
pub struct Hook(pub Weak<LocalModels>);

#[async_trait::async_trait]
impl kagent_providers::router::LocalRouter for Hook {
    async fn ensure(&self) -> anyhow::Result<Access> {
        let lm = self.0.upgrade().ok_or_else(|| anyhow::anyhow!("the daemon is stopping"))?;
        lm.ensure_router().await.map_err(anyhow::Error::msg)
    }

    fn begin(&self) -> InFlight {
        InFlight(Box::new(LocalModels::flight_of(&self.0)))
    }
}

impl LocalModels {
    fn flight_of(me: &Weak<LocalModels>) -> Flight {
        if let Some(lm) = me.upgrade() {
            lm.router.st.lock().unwrap().in_flight += 1;
        }
        Flight(me.clone())
    }

    /// A request of the daemon's own to the router (a Load, a measurement): in flight like a conversation's, so no restart cuts it.
    pub(crate) fn router_flight(self: &Arc<Self>) -> Flight {
        Self::flight_of(&Arc::downgrade(self))
    }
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
            (Some(p), Some(k), RState::Running) if !p.exited.load(Ordering::SeqCst) => Some(Access { base_url: format!("{}/v1", self.router_base(p.port)), key: k.clone() }),
            _ => None,
        }
    }

    /// The router runs and answers here: started when it does not (the first local request, a Load, or the daemon's start).
    pub async fn ensure_router(self: &Arc<Self>) -> Result<Access, String> {
        let _one = self.router.starting.lock().await;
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
    async fn start_router(self: &Arc<Self>) -> Result<Access, String> {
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
        let have = llama_args::probe(&self.llama_help(&bin).await);
        let built = self.build_presets(&bin, &have).await;
        let written = presets::write(&built.presets, &have);
        let dir = self.router_dir();
        let prepared = (|| -> std::io::Result<String> {
            std::fs::create_dir_all(&dir)?;
            std::fs::create_dir_all(self.cache_dir())?;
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
        let systemd_run = crate::appwin::scope::under_systemd().then(|| kagent_core::tools::xdg::which("systemd-run")).flatten();
        let argv = crate::coders::env::command(&bin.display().to_string(), &args.args, false, &shell, systemd_run.as_deref().map(|p| (p, "KAgent llama.cpp router")));
        let env = crate::coders::env::build(std::env::vars(), &[]);
        let mut child = match crate::coders::runner::spawn(&argv, &env, &dir) {
            Ok(c) => c,
            Err(e) => return fail(self, RState::Failed, format!("llama-server could not be started ({e})")),
        };
        let pid = child.id().unwrap_or(0);
        drop(child.stdin.take());
        let stderr = Arc::new(Mutex::new(String::new()));
        let err_pipe = router_proc::drain(child.stderr.take(), Some(stderr.clone()));
        router_proc::drain(child.stdout.take(), None);
        let exited = Arc::new(AtomicBool::new(false));
        self.write_record(Some(&Record { pid, port }));
        // The process is recorded before its exit is watched: an exit at once is still a crash of this process.
        {
            let mut st = self.router.st.lock().unwrap();
            st.state = RState::Starting;
            st.proc = Some(Proc { pid, port, stderr: stderr.clone(), exited: exited.clone(), stopping: Arc::new(AtomicBool::new(false)) });
            st.error = None;
            st.skipped = args.skipped.into_iter().chain(written.skipped).chain(built.notes).collect();
            st.presets_text = written.text;
            st.rows = built.rows.clone();
            st.key = Some(key.clone());
        }
        {
            let (exited, me) = (exited.clone(), Arc::downgrade(self));
            tokio::spawn(async move {
                let _ = child.wait().await;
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
                let why = format!("llama-server ended before it was ready: {}", router_proc::last_line(&stderr.lock().unwrap()));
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
            let line = router_proc::last_line(&p.stderr.lock().unwrap());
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
            st.proc.take()
        };
        let Some(p) = p else { return };
        p.stopping.store(true, Ordering::SeqCst);
        if !p.exited.load(Ordering::SeqCst) && !router_proc::stop_group(p.pid, self.router_cfg.stop_wait).await {
            tracing::warn!("the llama.cpp router (pid {}) did not end in {} s after TERM: killed", p.pid, self.router_cfg.stop_wait.as_secs());
        }
        self.write_record(None);
        self.emit_pulls();
    }

    /// Stop and start again (the presets changed); waits for a start in progress. A request that began while it waited is not cut:
    /// the restart then waits for the last request to end.
    pub(crate) async fn restart_router(self: &Arc<Self>) {
        let _one = self.router.starting.lock().await;
        {
            let mut st = self.router.st.lock().unwrap();
            if st.shut {
                return;
            }
            if st.in_flight > 0 {
                st.pending_restart = true;
                return;
            }
        }
        self.stop_router().await;
        if let Err(e) = self.start_router().await {
            tracing::warn!("the llama.cpp router did not start again: {e}");
        }
    }

    /// A file came or went, or the cards changed: when the router runs and its presets differ, it is restarted now if no request is in
    /// flight, else when the last one ends.
    pub fn presets_changed(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            if me.router.st.lock().unwrap().state != RState::Running {
                return;
            }
            let Some(bin) = me.llama_binary() else { return };
            let have = llama_args::probe(&me.llama_help(&bin).await);
            let text = presets::write(&me.build_presets(&bin, &have).await.presets, &have).text;
            let now = {
                let mut st = me.router.st.lock().unwrap();
                if text == st.presets_text || st.state != RState::Running {
                    return;
                }
                if st.in_flight > 0 {
                    st.pending_restart = true;
                }
                st.in_flight == 0
            };
            if now {
                me.restart_router().await;
            }
        });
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
