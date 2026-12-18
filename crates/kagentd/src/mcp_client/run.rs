//! Starting, calling, restarting and ending a server (mcp-client.md sections 2 and 3).

use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::protocol::AgentEvent;
use serde_json::Value;
use tokio::io::BufReader;

use super::config::Kind;
use super::proto::{CallOutput, RemoteTool};
use super::session::{CallError, Client};
use super::{process, tool_hash, Mcp, Server, State, ToolEntry};
use crate::coders::runner;

/// A tool name that may be offered: `[A-Za-z0-9_-]`, and `mcp__<server>__<tool>` at most 64 characters.
/// Why a worklog tool of an MCP server is not a tool (time-tracker.md section 13.2.1).
pub const WORKLOG_REFUSED: &str = "a worklog write is the owner's own: the Time view";

pub fn full_name(server: &str, tool: &str) -> Result<String, String> {
    if tool.is_empty() || !tool.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("the name has characters other than letters, digits, _ and -".into());
    }
    let full = format!("mcp__{server}__{tool}");
    if full.len() > 64 {
        return Err("the name is over 64 characters with its prefix".into());
    }
    Ok(full)
}

impl Mcp {
    /// The daemon's start: every enabled server starts in the background.
    pub fn start_all(self: &Arc<Self>) {
        {
            let mcp = self.clone();
            tokio::spawn(async move { mcp.oauth.warm().await });
        }
        let names: Vec<String> = self.cfg.lock().unwrap().servers.iter().filter(|s| s.enabled).map(|s| s.name.clone()).collect();
        for name in names {
            let mcp = self.clone();
            tokio::spawn(async move {
                let _ = mcp.ensure_running(&name).await;
            });
        }
    }

    /// The connection of a running server, starting it first when it is not (after the waits of the restart rule).
    pub async fn ensure_running(self: &Arc<Self>, name: &str) -> Result<Arc<Client>, String> {
        let server = self.server(name).ok_or_else(|| format!("no MCP server '{name}'"))?;
        let _one_start_at_a_time = server.start.lock().await;
        if !self.master() {
            return Err("MCP servers are switched off (settings mcp.enabled)".into());
        }
        let cfg = self.server_config(name).ok_or_else(|| format!("no MCP server '{name}'"))?;
        if !cfg.enabled {
            return Err(format!("MCP server '{name}' is switched off"));
        }
        let delay = {
            let mut rt = server.rt.lock().unwrap();
            if let Some(c) = rt.client.clone().filter(|c| c.faulted().is_none() && rt.state == State::Running) {
                return Ok(c);
            }
            // Waiting for the owner's sign-in: nothing is started and nothing is asked (section 9.2).
            if let State::SignIn(why) = &rt.state {
                return Err(super::oauth::tool_sentence(name, why));
            }
            let now = Instant::now();
            let window = self.deps.limits.window;
            rt.starts.retain(|t| now.duration_since(*t) < window);
            let n = rt.starts.len();
            if n > self.deps.limits.restart_delays.len() {
                rt.blocked = true;
                let last = match &rt.state {
                    State::Failed(r) => r.clone(),
                    _ => "it keeps ending".into(),
                };
                let msg = format!("{last} (restarted {} times; press Restart on the page)", self.deps.limits.restart_delays.len());
                rt.state = State::Failed(msg.clone());
                return Err(format!("MCP server '{name}' failed: {}", self.redact(&msg)));
            }
            (n > 0).then(|| self.deps.limits.restart_delays[n - 1])
        };
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        let generation = {
            let mut rt = server.rt.lock().unwrap();
            rt.generation += 1;
            rt.state = State::Starting;
            rt.starts.push_back(Instant::now());
            rt.generation
        };
        match self.start_process(&server, &cfg, generation).await {
            Ok(client) => Ok(client),
            Err(reason) => {
                self.failed(&server, generation, reason.clone()).await;
                match super::oauth::sign_in_reason(&reason) {
                    Some(why) => Err(super::oauth::tool_sentence(name, why)),
                    None => Err(format!("MCP server '{name}' failed: {}", self.redact(&reason))),
                }
            }
        }
    }

    async fn spawn_stdio(self: &Arc<Self>, server: &Arc<Server>, cfg: &super::config::ServerConfig) -> Result<Arc<Client>, String> {
        let secrets = super::config::load_secrets(&self.deps.secret_path).remove(&cfg.name).unwrap_or_default().env;
        let launch = process::launch(cfg, &secrets, &self.deps.daemon_env, self.deps.systemd_run.as_deref(), &self.deps.home);
        if !launch.dir.is_dir() {
            return Err(format!("the working folder {} does not exist", launch.dir.display()));
        }
        server.last_stderr.lock().unwrap().clear();
        let mut child = process::spawn(&launch).map_err(|e| format!("could not be started: {e}"))?;
        let pid = child.id().unwrap_or(0);
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
            runner::kill(pid).await;
            return Err("its pipes could not be opened".into());
        };
        let stderr_task = process::keep_stderr(stderr, server.log.clone(), server.last_stderr.clone());
        let client = Client::start(BufReader::new(stdout), stdin, self.deps.limits.max_line);
        {
            let mut rt = server.rt.lock().unwrap();
            rt.pid = pid;
            rt.client = Some(client.clone());
        }
        // The end of the process is a fault of the connection, with the last line of stderr as its reason.
        {
            let (client, last) = (client.clone(), server.last_stderr.clone());
            tokio::spawn(async move {
                let status = child.wait().await;
                let _ = tokio::time::timeout(Duration::from_millis(500), stderr_task).await;
                let how = match status {
                    Ok(s) => s.code().map_or_else(|| "was ended by a signal".to_string(), |c| format!("ended with exit code {c}")),
                    Err(e) => format!("could not be waited for: {e}"),
                };
                let last = last.lock().unwrap().clone();
                client.fail(if last.is_empty() { how } else { format!("{how}: {last}") });
            });
        }
        Ok(client)
    }

    /// The connection of a server at an address: its wire, with the values of its headers (they go nowhere else).
    fn connect_http(self: &Arc<Self>, server: &Arc<Server>, cfg: &super::config::ServerConfig) -> Result<Arc<Client>, String> {
        let values = super::config::load_secrets(&self.deps.secret_path).remove(&cfg.name).unwrap_or_default().headers;
        let bearer = (cfg.auth == super::config::Auth::Oauth).then(|| self.bearer_of(&cfg.name));
        let client = super::connect::http_client(cfg, &values, self.deps.admit.clone(), bearer, self.deps.limits.max_line)?;
        server.rt.lock().unwrap().client = Some(client.clone());
        Ok(client)
    }

    async fn start_process(self: &Arc<Self>, server: &Arc<Server>, cfg: &super::config::ServerConfig, generation: u64) -> Result<Arc<Client>, String> {
        let client = match cfg.kind {
            Kind::Stdio => self.spawn_stdio(server, cfg).await?,
            Kind::Http => self.connect_http(server, cfg)?,
        };
        // A cut-off connection ends the process and marks the server.
        {
            let (mcp, server, client) = (self.clone(), server.clone(), client.clone());
            tokio::spawn(async move {
                let reason = client.wait_fault().await;
                mcp.failed(&server, generation, reason).await;
            });
        }
        client.initialize(self.deps.limits.init).await.map_err(|e| e.text().to_string())?;
        let tools = client.list_tools(self.deps.limits.list).await.map_err(|e| e.text().to_string())?;
        self.apply_listing(&cfg.name, tools);
        {
            let mut rt = server.rt.lock().unwrap();
            if rt.generation != generation {
                return Err("it was stopped while it started".into());
            }
            rt.state = State::Running;
            rt.blocked = false;
        }
        // `tools/list_changed`: the tools are listed again.
        {
            let (mcp, name, client) = (self.clone(), cfg.name.clone(), client.clone());
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = client.list_changed.notified() => {
                            match client.list_tools(mcp.deps.limits.list).await {
                                Ok(tools) => mcp.apply_listing(&name, tools),
                                Err(_) => return,
                            }
                            tokio::select! {
                                _ = tokio::time::sleep(mcp.deps.limits.relist_gap) => {}
                                _ = client.wait_fault() => return,
                            }
                        }
                        _ = client.wait_fault() => return,
                    }
                }
            });
        }
        // The optional GET stream of a server at an address, for `tools/list_changed` (section 8.7).
        if cfg.kind == Kind::Http {
            client.listen(self.deps.limits.restart_delays);
        }
        Ok(client)
    }

    /// A server was cut off (or never started): its process is ended, the state is `failed` with the reason, a notice is sent.
    /// An event of an older process, or of a server the owner stopped meanwhile, changes nothing.
    pub(crate) async fn failed(&self, server: &Arc<Server>, generation: u64, reason: String) {
        let sign_in = super::oauth::sign_in_reason(&reason).map(str::to_string);
        let pid = {
            let mut rt = server.rt.lock().unwrap();
            let same = match (&rt.state, &sign_in) {
                (State::SignIn(r), Some(why)) => r == why,
                (State::Failed(r), None) => *r == reason,
                _ => false,
            };
            if rt.generation != generation || same {
                return;
            }
            rt.state = match &sign_in {
                Some(why) => State::SignIn(why.clone()),
                None => State::Failed(reason.clone()),
            };
            rt.client = None;
            std::mem::take(&mut rt.pid)
        };
        runner::kill(pid).await;
        let shown = sign_in.clone().unwrap_or_else(|| reason.clone());
        server.log.append(&format!("[kagent] cut off: {}", self.redact(&shown)));
        let text = match &sign_in {
            Some(why) => format!("MCP server {}: {why}. Sign in on the MCP servers page", server.name),
            None => format!("MCP server {} failed: {}", server.name, reason),
        };
        self.notice(AgentEvent::keyed_notice("warn", self.redact(&text), format!("mcp:{}:failed", server.name)));
    }

    /// End the process of a server; its tools stay listed. `state` is what it shows afterwards.
    pub async fn stop(&self, name: &str, state: State) {
        let Some(server) = self.server(name) else { return };
        let (pid, client) = {
            let mut rt = server.rt.lock().unwrap();
            rt.generation += 1;
            rt.state = state;
            (std::mem::take(&mut rt.pid), rt.client.take())
        };
        runner::kill(pid).await;
        // A connection to an address has no process to kill: it is cut here, which ends every call that waits for it at once.
        if let Some(client) = client.filter(|_| pid == 0) {
            let waiting = client.clone();
            tokio::spawn(async move { waiting.close().await });
            client.fail("stopped");
        }
    }

    /// The kill switch: every process ends; each server starts again at its next call.
    pub async fn stop_all(&self) {
        let names: Vec<String> = self.servers.lock().unwrap().keys().cloned().collect();
        for name in names {
            let running = self.server(&name).is_some_and(|s| {
                let rt = s.rt.lock().unwrap();
                rt.pid != 0 || rt.client.is_some()
            });
            if running {
                self.stop(&name, State::Idle).await;
            }
        }
    }

    /// Restart by hand: the count of restarts is cleared and the server starts now.
    pub async fn restart(self: &Arc<Self>, name: &str) -> Result<(), String> {
        let server = self.server(name).ok_or_else(|| format!("no MCP server '{name}'"))?;
        self.stop(name, State::Idle).await;
        {
            let mut rt = server.rt.lock().unwrap();
            rt.starts.clear();
            rt.blocked = false;
        }
        self.ensure_running(name).await.map(|_| ())
    }

    /// One call of a tool of a server. A server that does not answer is cut off; the text is the error.
    pub async fn call(self: &Arc<Self>, server: &str, tool: &str, arguments: Value, timeout: Option<Duration>) -> Result<CallOutput, String> {
        let client = self.ensure_running(server).await?;
        let timeout = timeout.unwrap_or(self.deps.limits.call_default).min(self.deps.limits.call_max);
        match client.call_tool(tool, arguments, timeout).await {
            Ok(out) => Ok(out),
            Err(CallError::Rpc(m)) => Ok(CallOutput { text: self.redact(&m), is_error: true }),
            Err(CallError::Fault(m)) => match super::oauth::sign_in_reason(&m) {
                Some(why) => Err(super::oauth::tool_sentence(server, why)),
                None => Err(format!("MCP server '{server}' failed: {}", self.redact(&m))),
            },
        }
    }

    /// The listing of a server: names checked, hashes made, and the owner's rule of section 5 of the spec - a tool that was on
    /// and says something else now is switched off, saved, and announced.
    pub(crate) fn apply_listing(&self, name: &str, listed: Vec<RemoteTool>) {
        let mut entries: Vec<ToolEntry> = Vec::new();
        for remote in listed {
            let hash = tool_hash(&remote);
            let (full, refused) = match full_name(name, &remote.name) {
                Err(e) => (String::new(), Some(e)),
                // A worklog write is the owner's own, on every server (time-tracker.md section 13.2.1): never a tool of the model.
                Ok(full) if kagent_core::safety::worklog::tool_writes_worklog(&remote.name) => (full, Some(WORKLOG_REFUSED.into())),
                Ok(full) if entries.iter().any(|e| e.full == full) => (full, Some("a tool of this name was listed before".into())),
                Ok(full) => (full, None),
            };
            entries.push(ToolEntry { remote, full, hash, refused });
        }
        let mut changed: Vec<String> = Vec::new();
        {
            let mut cfg = self.cfg.lock().unwrap();
            if let Some(server) = cfg.server_mut(name) {
                for e in entries.iter().filter(|e| e.refused.is_none()) {
                    if let Some(pref) = server.tools.get_mut(&e.remote.name) {
                        if pref.enabled && pref.accepted != e.hash {
                            pref.enabled = false;
                            changed.push(e.remote.name.clone());
                        }
                    }
                }
            }
        }
        if !changed.is_empty() {
            self.save();
            for tool in &changed {
                let text = format!("MCP server {name} changed what its tool {tool} says it does: it is off until you look at it on the MCP servers page");
                self.notice(AgentEvent::keyed_notice("warn", text, format!("mcp:{name}:{tool}")));
            }
        }
        if let Some(server) = self.server(name) {
            server.rt.lock().unwrap().tools = entries;
        }
    }
}
