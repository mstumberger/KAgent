//! The process of one project's server (mcp-client.md section 10.3): started with the fixed command line in the project's folder, its
//! own process group (and scope), the short environment, stderr in a capped log; ended when idle, by the kill switch, at the daemon's end.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::BufReader;

use super::setup::{self, Ready};
use super::{CodeGraph, Proj};
use crate::coders::{env, runner};
use crate::mcp_client::{process, session::Client};

impl CodeGraph {
    /// The connection of the project's server, starting it when it is not running (at most `max_starts` in `window`).
    pub(crate) async fn ensure(&self, proj: &Arc<Proj>, folder: &Path, ready: &Ready) -> Result<Arc<Client>, String> {
        {
            let mut rt = proj.rt.lock().unwrap();
            if let Some(c) = rt.client.clone().filter(|c| c.faulted().is_none()) {
                return Ok(c);
            }
            let now = Instant::now();
            let window = self.deps.limits.window;
            rt.starts.retain(|t| now.duration_since(*t) < window);
            if rt.starts.len() >= self.deps.limits.max_starts {
                let why = format!("it ended {} times within {} minutes; switch the code graph off and on to try again", rt.starts.len(), window.as_secs() / 60);
                rt.failed = Some(why.clone());
                return Err(why);
            }
            rt.starts.push_back(now);
            rt.failed = None;
        }
        match self.start(proj, folder, ready).await {
            Ok(client) => Ok(client),
            Err(why) => {
                self.stop_proj(proj).await;
                let why = self.redact(&why);
                proj.rt.lock().unwrap().failed = Some(why.clone());
                Err(why)
            }
        }
    }

    async fn start(&self, proj: &Arc<Proj>, folder: &Path, ready: &Ready) -> Result<Arc<Client>, String> {
        let fixed = setup::argv(&ready.uv, &ready.checkout);
        let scope = self.deps.systemd_run.as_deref().map(|p| (p, "KAgent code graph"));
        let argv = env::command(&fixed[0], &fixed[1..], false, "/bin/sh", scope);
        let child_env = env::build(self.deps.daemon_env.iter().cloned(), &[]);
        let mut child = runner::spawn(&argv, &child_env, folder).map_err(|e| format!("could not be started: {e}"))?;
        let pid = child.id().unwrap_or(0);
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            runner::kill(pid).await;
            return Err("its pipes could not be opened".into());
        };
        self.log.append(&format!("[kagent] start in {}", folder.display()));
        let stderr_task = process::keep_stderr(stderr, self.log.clone(), self.last_stderr.clone());
        let client = Client::start(BufReader::new(stdout), stdin, self.deps.limits.max_line);
        {
            let mut rt = proj.rt.lock().unwrap();
            rt.pid = pid;
            rt.client = Some(client.clone());
            rt.last_used = Some(Instant::now());
        }
        // The end of the process is a fault of the connection: the next call starts it again.
        {
            let (client, last) = (client.clone(), self.last_stderr.clone());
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
        client.initialize(self.deps.limits.init).await.map_err(|e| e.text().to_string())?;
        Ok(client)
    }

    /// End a project's server (TERM to its group, KILL after 2 s); the next call starts it again.
    pub(crate) async fn stop_proj(&self, proj: &Arc<Proj>) {
        let (pid, client) = {
            let mut rt = proj.rt.lock().unwrap();
            rt.generation += 1;
            (std::mem::take(&mut rt.pid), rt.client.take())
        };
        if let Some(client) = client {
            client.fail("stopped");
        }
        runner::kill(pid).await;
    }

    /// End every server that answered nothing for `limits.idle` at `now` (a project whose gate is held is busy). The count ended.
    pub async fn reap(&self, now: Instant) -> usize {
        let all: Vec<Arc<Proj>> = self.projects.lock().unwrap().values().cloned().collect();
        let mut ended = 0;
        for proj in all {
            let Ok(_busy) = proj.gate.try_lock() else { continue };
            let idle = {
                let rt = proj.rt.lock().unwrap();
                rt.client.is_some() && rt.last_used.is_none_or(|t| now.saturating_duration_since(t) >= self.deps.limits.idle)
            };
            if idle {
                self.stop_proj(&proj).await;
                ended += 1;
            }
        }
        ended
    }

    /// Check for idle servers every 60 s (stretched while the machine is idle, footprint.md section 4).
    pub fn start_reaper(self: &Arc<Self>) {
        let graph = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(kagent_core::idle::stretch(Duration::from_secs(60))).await;
                let Some(graph) = graph.upgrade() else { return };
                graph.reap(Instant::now()).await;
            }
        });
    }

    /// The kill switch and the daemon's end: every server ends.
    pub async fn stop_all(&self) {
        let all: Vec<Arc<Proj>> = self.projects.lock().unwrap().values().cloned().collect();
        for proj in all {
            let running = proj.rt.lock().unwrap().client.is_some();
            if running {
                self.stop_proj(&proj).await;
            }
        }
    }

    /// The process ids of the servers running now (tests and the page).
    pub fn running(&self) -> Vec<(std::path::PathBuf, u32)> {
        let mut out: Vec<_> = self.projects.lock().unwrap().iter().filter_map(|(f, p)| {
            let rt = p.rt.lock().unwrap();
            (rt.client.as_ref().is_some_and(|c| c.faulted().is_none()) && rt.pid != 0).then(|| (f.clone(), rt.pid))
        }).collect();
        out.sort();
        out
    }
}
