//! A `llama-server` KAgent starts when the owner asks (local-models.md section 13): found on PATH, its
//! options probed, started in a scope of its own on loopback with the arguments the fit computed, offered as
//! a model of an OpenAI-compatible local provider, stopped when idle and at shutdown. KAgent installs
//! nothing: where it is not installed the page says what to install and nothing else changes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_providers::config::ModelEntry;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

use super::llama_args::{self, Opt, Spec};
use super::pull::{Outcome, Refusal};
use super::{library, placement, LocalModels};

pub const PROVIDER_NAME: &str = "llama.cpp (KAgent)";
const HELP_TIMEOUT: Duration = Duration::from_secs(10);

/// What a test changes: the binary, and how long the server gets to answer or sit idle.
#[derive(Clone)]
pub struct Runtime {
    /// A binary instead of `llama-server` on PATH (tests).
    pub bin: Option<PathBuf>,
    /// Look for `llama-server` on PATH; off in a test that needs it to be missing.
    pub search_path: bool,
    pub ready_timeout: Duration,
    /// Poll `GET /health` and `GET /slots`; off in tests with a fake that serves no HTTP.
    pub http: bool,
    pub idle_check: Duration,
    /// Idle time before the server is stopped, instead of `models.idleMinutes` (tests).
    pub idle_after: Option<Duration>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self { bin: None, search_path: true, ready_timeout: Duration::from_secs(120), http: true, idle_check: Duration::from_secs(30), idle_after: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SrvState {
    Starting,
    Running,
    Failed,
}

/// The one server of this daemon.
pub struct Server {
    pub path: String,
    pub alias: String,
    pub port: u16,
    pub pid: u32,
    pub state: SrvState,
    pub error: Option<String>,
    pub skipped: Vec<String>,
    stderr: Arc<Mutex<String>>,
    exited: Arc<AtomicBool>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Record {
    pid: u32,
    port: u16,
    path: String,
}

impl LocalModels {
    pub fn llama_binary(&self) -> Option<PathBuf> {
        self.llama.bin.clone().or_else(|| self.llama.search_path.then(|| kagent_core::tools::xdg::which("llama-server")).flatten())
    }

    /// `llama-server --help` of the installed binary, stdout and stderr together.
    async fn llama_help(&self, bin: &Path) -> String {
        let run = kagent_core::footprint::tokio_command(bin).arg("--help").kill_on_drop(true).output();
        match tokio::time::timeout(HELP_TIMEOUT, run).await {
            Ok(Ok(o)) => format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
            _ => String::new(),
        }
    }

    /// `runtimes.llamaServer` of `GET /api/local-models`.
    pub async fn llama_info(&self) -> Value {
        let Some(bin) = self.llama_binary() else {
            return json!({"installed": false, "path": null, "options": [], "missing": [], "hint": "llama.cpp's llama-server is not installed. Install it from your distribution or build it from github.com/ggml-org/llama.cpp, then press Refresh. KAgent installs nothing."});
        };
        let have = llama_args::probe(&self.llama_help(&bin).await);
        let missing: Vec<&str> = Opt::ALL.iter().filter(|o| !have.iter().any(|(h, _)| h == *o)).map(|o| o.names()[0]).collect();
        let options: Vec<&str> = have.iter().map(|(_, n)| *n).collect();
        json!({"installed": true, "path": bin, "options": options, "missing": missing, "hint": null, "server": self.server_view()})
    }

    /// The running (or failed) server for the page.
    pub fn server_view(&self) -> Value {
        match &*self.server.lock().unwrap() {
            None => Value::Null,
            Some(s) => json!({"path": s.path, "alias": s.alias, "port": s.port, "state": s.state, "error": s.error, "skipped": s.skipped, "pid": s.pid}),
        }
    }

    fn record_file(&self) -> PathBuf {
        self.dirs.data.join("models").join("servers.json")
    }

    fn write_record(&self, r: Option<&Record>) {
        let f = self.record_file();
        match r {
            Some(r) => {
                if let Some(d) = f.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::write(&f, serde_json::to_string(r).unwrap_or_default());
            }
            None => {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    /// At startup: a server the last daemon left (it crashed) is stopped if it is still ours.
    pub async fn stop_leftover_server(&self) {
        let Some(r) = std::fs::read_to_string(self.record_file()).ok().and_then(|t| serde_json::from_str::<Record>(&t).ok()) else { return };
        let cmdline = std::fs::read(format!("/proc/{}/cmdline", r.pid)).unwrap_or_default();
        let ours = String::from_utf8_lossy(&cmdline).contains("llama-server") || String::from_utf8_lossy(&cmdline).contains(&r.path);
        if r.pid > 1 && ours {
            tracing::info!("stopping the llama-server (pid {}) a crashed daemon left", r.pid);
            crate::coders::runner::kill(r.pid).await;
        }
        self.write_record(None);
    }

    /// `POST /api/local-models/library/serve {path}`: start a server for a file of the library.
    pub async fn start_server(self: &Arc<Self>, raw: &str, offload: bool) -> Outcome<Value> {
        let bin = self.llama_binary().ok_or_else(|| Refusal::Conflict("llama-server is not installed: install llama.cpp (from your distribution, or build github.com/ggml-org/llama.cpp), then press Refresh. KAgent installs nothing.".into()))?;
        let path = PathBuf::from(raw);
        let found = self.found().into_iter().find(|f| f.path == path).ok_or_else(|| Refusal::Missing(format!("{raw} is not in the library")))?;
        if self.server.lock().unwrap().as_ref().is_some_and(|s| s.state != SrvState::Failed) {
            self.stop_server().await.ok();
        }
        let header = library::header_of(&path).map_err(|e| Refusal::Invalid(format!("{raw} is not a model file this server can read: {e}")))?;
        let machine = self.machine().await;
        let size_mb = std::fs::metadata(&path).map(|m| m.len() / (1024 * 1024)).unwrap_or(0);
        let need = placement::need_for_file(size_mb);
        let sparse = placement::is_sparse(header.name.as_deref().unwrap_or(""), header.expert_count);
        let place = placement::place(need, &machine.gpus, machine.ram_free_mb, machine.ram_total_mb, offload || sparse);
        if place.class == placement::Class::TooBig {
            return Err(Refusal::Conflict(place.note.unwrap_or_else(|| "it does not fit this machine".into())));
        }
        let plan = llama_args::plan(place.class, need, place.gpu_mb, place.ram_mb, &machine.gpus, header.block_count, sparse);
        let have = llama_args::probe(&self.llama_help(&bin).await);
        let port = free_port().map_err(|e| Refusal::Upstream(format!("no free port on loopback ({e})")))?;
        let alias = super::register::ollama_name(&path).trim_start_matches("kagent/").to_string();
        let context = header.context_length.map(|c| c.min(32768)).unwrap_or(8192);
        let spec = Spec { model: &path, port, context, alias: &alias, has_template: header.has_chat_template, plan: &plan };
        let built = llama_args::build(&spec, &have).map_err(Refusal::Conflict)?;

        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let systemd_run = crate::appwin::scope::under_systemd().then(|| kagent_core::tools::xdg::which("systemd-run")).flatten();
        let argv = crate::coders::env::command(&bin.display().to_string(), &built.args, false, &shell, systemd_run.as_deref().map(|p| (p, "KAgent llama-server")));
        let env = crate::coders::env::build(std::env::vars(), &[]);
        let dir = self.dirs.data.join("models");
        std::fs::create_dir_all(&dir).map_err(|e| Refusal::Upstream(format!("{} could not be made ({e})", dir.display())))?;
        let mut child = crate::coders::runner::spawn(&argv, &env, &dir).map_err(|e| Refusal::Upstream(format!("llama-server could not be started ({e})")))?;
        let pid = child.id().unwrap_or(0);
        drop(child.stdin.take());
        let stderr = Arc::new(Mutex::new(String::new()));
        drain(child.stderr.take(), Some(stderr.clone()));
        drain(child.stdout.take(), None);
        let exited = Arc::new(AtomicBool::new(false));
        {
            let exited = exited.clone();
            tokio::spawn(async move {
                let _ = child.wait().await;
                exited.store(true, Ordering::SeqCst);
            });
        }
        self.write_record(Some(&Record { pid, port, path: raw.to_string() }));
        *self.server.lock().unwrap() = Some(Server { path: raw.into(), alias: alias.clone(), port, pid, state: SrvState::Starting, error: None, skipped: built.skipped, stderr, exited });
        self.emit_pulls();

        let me = self.clone();
        let (ctx, vision) = (header.context_length, found.has_projector);
        let roles = library::guess_roles(Some(&header), vision).iter().any(|r| *r == "chat");
        tokio::spawn(async move { me.await_ready(pid, port, alias, ctx, roles).await });
        Ok(self.server_view())
    }

    /// Wait for the server to answer, then offer it as a model; a process that ends first is a failure with its words.
    async fn await_ready(self: Arc<Self>, pid: u32, port: u16, alias: String, context: Option<u64>, chat: bool) {
        let end = Instant::now() + self.llama.ready_timeout;
        loop {
            let (exited, tail) = {
                let s = self.server.lock().unwrap();
                match s.as_ref().filter(|s| s.pid == pid) {
                    None => return,
                    Some(s) => (s.exited.load(Ordering::SeqCst), s.stderr.lock().unwrap().clone()),
                }
            };
            if exited {
                let why = tail.lines().rev().find(|l| !l.trim().is_empty()).map(str::to_string).unwrap_or_else(|| "it ended without saying why".into());
                return self.server_failed(pid, format!("llama-server ended before it was ready: {why}"));
            }
            let ready = if self.llama.http { health(port).await } else { tokio::time::sleep(Duration::from_millis(150)).await; !self.server.lock().unwrap().as_ref().is_none_or(|s| s.exited.load(Ordering::SeqCst)) };
            if ready {
                break;
            }
            if Instant::now() > end {
                crate::coders::runner::kill(pid).await;
                return self.server_failed(pid, format!("llama-server did not answer in {} s", self.llama.ready_timeout.as_secs()));
            }
            if self.llama.http {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        if let Err(e) = self.offer_server_model(port, &alias, context, chat) {
            tracing::warn!("llama-server runs but could not be offered as a model: {e}");
        }
        if let Some(s) = self.server.lock().unwrap().as_mut().filter(|s| s.pid == pid) {
            s.state = SrvState::Running;
        }
        self.emit_pulls();
        let me = self.clone();
        tokio::spawn(async move { me.watch_idle(pid).await });
    }

    fn server_failed(&self, pid: u32, why: String) {
        tracing::warn!("llama-server: {why}");
        if let Some(s) = self.server.lock().unwrap().as_mut().filter(|s| s.pid == pid) {
            s.state = SrvState::Failed;
            s.error = Some(why);
        }
        self.write_record(None);
        self.emit_pulls();
    }

    /// The provider `llama.cpp (KAgent)` (an OpenAI-compatible one, no key) points at this port; the alias is its model.
    fn offer_server_model(&self, port: u16, alias: &str, context: Option<u64>, chat: bool) -> Result<(), String> {
        let base = format!("http://127.0.0.1:{port}/v1");
        let file = self.providers.providers();
        let existing = file.providers.values().find(|p| p.template_id == "custom" && p.name == PROVIDER_NAME).cloned();
        let provider = match existing {
            Some(p) => p,
            None => self.providers.add_from_template("custom", Some(PROVIDER_NAME.into()), Some(base.clone()), None, Default::default(), None).map_err(|e| format!("{e:#}"))?,
        };
        self.providers
            .update(&provider.id, |p| {
                p.api.base_url = base.clone();
                p.enabled = true;
                if !p.models.iter().any(|m| m.id == alias) {
                    p.models.push(ModelEntry { id: alias.to_string(), name: alias.to_string(), enabled: true, roles: if chat { vec!["chat".into()] } else { Vec::new() }, smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: true });
                }
                if let Some(row) = p.models.iter_mut().find(|m| m.id == alias) {
                    row.enabled = true;
                    row.config.context_window = context;
                }
            })
            .map(|_| ())
            .map_err(|e| format!("{e:#}"))
    }

    /// The idle time after which a server KAgent started is stopped: the setting, at most a minute on battery (footprint.md section 7.3).
pub fn idle_limit(setting: Duration) -> Duration {
    if kagent_core::power::allow(kagent_core::power::Consumer::LocalModels) { setting } else { setting.min(Self::BATTERY_IDLE) }
}

/// A llama-server stops after this long idle on battery.
pub const BATTERY_IDLE: Duration = Duration::from_secs(60);

/// Stop the server when nothing has run on it for the idle time.
    async fn watch_idle(self: Arc<Self>, pid: u32) {
        let mut last_busy = Instant::now();
        let mut cpu = cpu_ticks(pid);
        loop {
            tokio::time::sleep(self.llama.idle_check).await;
            let port = match self.server.lock().unwrap().as_ref().filter(|s| s.pid == pid && s.state == SrvState::Running) {
                Some(s) => s.port,
                None => return,
            };
            let busy = match if self.llama.http { slots_busy(port).await } else { None } {
                Some(b) => b,
                None => {
                    let now = cpu_ticks(pid);
                    let moved = now > cpu;
                    cpu = now;
                    moved
                }
            };
            if busy {
                last_busy = Instant::now();
            }
            let limit = Self::idle_limit(self.llama.idle_after.unwrap_or_else(|| Duration::from_secs(60 * self.settings.read().unwrap().models_config().idle_minutes as u64)));
            if last_busy.elapsed() >= limit {
                tracing::info!("llama-server (pid {pid}) idle for {} s: stopped", last_busy.elapsed().as_secs());
                let _ = self.stop_server().await;
                return;
            }
        }
    }

    /// `DELETE /api/local-models/library/serve`, idle, and shutdown: the process group gets TERM, then KILL.
    pub async fn stop_server(&self) -> Outcome<()> {
        let s = self.server.lock().unwrap().take().ok_or_else(|| Refusal::Missing("no llama-server is running".into()))?;
        if !s.exited.load(Ordering::SeqCst) {
            crate::coders::runner::kill(s.pid).await;
        }
        self.write_record(None);
        self.emit_pulls();
        Ok(())
    }

    /// The daemon is stopping.
    pub async fn shutdown(&self) {
        let _ = self.stop_server().await;
    }
}

fn free_port() -> std::io::Result<u16> {
    Ok(std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Read a pipe to its end so the process never blocks on it; the last 8000 characters of `keep` are kept.
fn drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(pipe: Option<R>, keep: Option<Arc<Mutex<String>>>) {
    let Some(mut pipe) = pipe else { return };
    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        while let Ok(n) = pipe.read(&mut buf).await {
            if n == 0 {
                break;
            }
            if let Some(k) = &keep {
                let mut k = k.lock().unwrap();
                k.push_str(&String::from_utf8_lossy(&buf[..n]));
                if k.len() > 16_000 {
                    let cut = k.len() - 8_000;
                    let at = (cut..k.len()).find(|i| k.is_char_boundary(*i)).unwrap_or(k.len());
                    k.drain(..at);
                }
            }
        }
    });
}

async fn health(port: u16) -> bool {
    let c = reqwest::Client::builder().timeout(Duration::from_secs(2)).build().unwrap_or_default();
    c.get(format!("http://127.0.0.1:{port}/health")).send().await.is_ok_and(|r| r.status().is_success())
}

/// Whether any slot is processing, from `GET /slots`; `None` when the server does not tell.
async fn slots_busy(port: u16) -> Option<bool> {
    let c = reqwest::Client::builder().timeout(Duration::from_secs(2)).build().ok()?;
    let v: Value = c.get(format!("http://127.0.0.1:{port}/slots")).send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    Some(v.as_array()?.iter().any(|s| s["is_processing"].as_bool().unwrap_or(false)))
}

/// utime + stime of a process in clock ticks.
fn cpu_ticks(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let after = stat.rsplit_once(')').map(|(_, r)| r.to_string()).unwrap_or_default();
    let f: Vec<&str> = after.split_whitespace().collect();
    f.get(11).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0) + f.get(12).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0)
}
