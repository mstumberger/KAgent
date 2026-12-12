//! One call of a read tool for a model (mcp-client.md sections 10.4 to 10.6): the project's checks, the owner's yes before the first
//! index, the build on that yes, an update before a query when the tree changed, then the call. The maintenance tools are the daemon's.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::{git, walk, CodeGraph, Proj, MAINTENANCE, READ_TOOLS};
use crate::mcp_client::proto::CallOutput;
use crate::mcp_client::session::{CallError, Client};

/// Who calls: the session, its folder, and whether nobody watches the turn.
pub struct Caller<'a> {
    pub session_id: &'a str,
    pub project: Option<&'a str>,
    pub unattended: bool,
    pub cancel: &'a CancellationToken,
}

impl CodeGraph {
    /// Run read tool `tool` for a model. `Err` is a sentence for the model (nothing was run on the server).
    pub async fn query(&self, caller: Caller<'_>, tool: &str, arguments: Value) -> Result<CallOutput, String> {
        if MAINTENANCE.contains(&tool) || !READ_TOOLS.contains(&tool) {
            return Err(format!("{tool} is not a tool of the code graph a model may call"));
        }
        let ready = self.ready().map_err(|e| format!("the code graph is not available ({e})"))?;
        let given = caller.project.ok_or("this conversation has no project folder, so it has no code graph")?;
        let folder = kagent_core::tools::sessions_edit::check_folder(given, self.deps.own_dirs.clone()).await?;
        let key = folder.display().to_string();
        let proj = self.proj(&folder);
        let _one = tokio::select! {
            g = proj.gate.lock() => g,
            _ = caller.cancel.cancelled() => return Err("the call was cancelled".into()),
        };
        if proj.rt.lock().unwrap().declined {
            return Err(format!("the owner did not allow indexing of {key}: read the files instead"));
        }
        let scan = self.check_project(&proj, &folder).await?;
        let approved = self.store.get(&key);
        let asked_now = approved.is_none();
        if asked_now {
            if caller.unattended {
                return Err(format!("the owner has not allowed the code graph in {key} yet: read the files instead"));
            }
            let asker = self.asker().ok_or("nobody can be asked to allow the index")?;
            if !asker.ask(caller.session_id, &key, caller.cancel).await {
                proj.rt.lock().unwrap().declined = true;
                return Err(format!("the owner did not allow indexing of {key}: read the files instead"));
            }
            self.store.approve(&key);
        }
        let client = self.ensure(&proj, &folder, &ready).await?;
        let recorded = approved.and_then(|a| a.fingerprint);
        if asked_now || recorded.is_none() {
            // The yes just now, or a build that never finished: the whole index, then the exclude line.
            self.maintain(&client, &proj, "build_graph").await?;
            self.exclude(&proj, &folder);
            self.record(&folder, &key).await;
        } else if scan.is_some_and(|s| s.capped || recorded != Some(s.fingerprint)) {
            // A walk that stopped at the cap (an allowed project) has no fingerprint: it updates whenever it is walked.
            self.maintain(&client, &proj, "update_graph").await?;
            self.record(&folder, &key).await;
        }
        self.touch(&proj);
        let out = tokio::select! {
            out = client.call_tool(tool, arguments, self.deps.limits.call) => out,
            _ = caller.cancel.cancelled() => return Err("the call was cancelled".into()),
        };
        self.touch(&proj);
        match out {
            Ok(out) => Ok(CallOutput { text: self.redact(&out.text), is_error: out.is_error }),
            Err(CallError::Rpc(m)) => Ok(CallOutput { text: self.redact(&m), is_error: true }),
            Err(CallError::Fault(m)) => {
                self.stop_proj(&proj).await;
                Err(format!("the code graph server failed: {}", self.redact(&m)))
            }
        }
    }

    fn touch(&self, proj: &Arc<Proj>) {
        proj.rt.lock().unwrap().last_used = Some(Instant::now());
    }

    /// A daemon call of a maintenance tool. An error of the server is a failed query.
    async fn maintain(&self, client: &Arc<Client>, proj: &Arc<Proj>, tool: &str) -> Result<(), String> {
        self.touch(proj);
        let out = client.call_tool(tool, serde_json::json!({}), self.deps.limits.build).await;
        self.touch(proj);
        match out {
            Ok(o) if !o.is_error => Ok(()),
            Ok(o) => Err(format!("the code graph's {tool} failed: {}", self.redact(&crate::mcp_client::untrusted::line(&o.text, 300)))),
            Err(e) => Err(format!("the code graph's {tool} failed: {}", self.redact(&crate::mcp_client::untrusted::line(e.text(), 300)))),
        }
    }

    /// The fingerprint after a build or an update.
    async fn record(&self, folder: &Path, key: &str) {
        let (root, cap, past) = (folder.to_path_buf(), self.deps.limits.max_entries, self.section().allows_links(folder));
        if let Ok(scan) = tokio::task::spawn_blocking(move || walk::scan(&root, cap, past)).await {
            self.store.set_fingerprint(key, scan.fingerprint);
        }
    }

    fn exclude(&self, proj: &Arc<Proj>, folder: &Path) {
        if let git::Exclude::ByHand(why) = git::add_exclude(folder) {
            proj.rt.lock().unwrap().note = Some(format!("add {} to the git exclude file by hand: {why}", git::LINE));
        }
    }

    /// The checks of section 10.4, at most once every `scan_gap`: `Some(scan)` when the project was walked now. A refusal ends the
    /// server, is told to the owner once, and is the call's error.
    async fn check_project(&self, proj: &Arc<Proj>, folder: &Path) -> Result<Option<walk::Scan>, String> {
        let recent = proj.rt.lock().unwrap().last_scan.is_some_and(|t| t.elapsed() < self.deps.limits.scan_gap);
        if recent {
            return match proj.rt.lock().unwrap().refused.clone() {
                Some(why) => Err(refusal_text(folder, &why)),
                None => Ok(None),
            };
        }
        let allowed = self.section().allows_links(folder);
        let (root, cap) = (folder.to_path_buf(), self.deps.limits.max_entries);
        let found: (Option<PathBuf>, walk::Scan) = tokio::task::spawn_blocking(move || (git::repository_above(&root), walk::scan(&root, cap, allowed))).await.map_err(|e| format!("the project could not be walked: {e}"))?;
        let (above, scan) = found;
        let why = match above {
            Some(top) => Some(format!("the code graph indexes the whole git repository at {}: attach that folder", top.display())),
            None if allowed => None,
            None => scan.refusal(cap),
        };
        let told = {
            let mut rt = proj.rt.lock().unwrap();
            rt.last_scan = Some(Instant::now());
            rt.refused = why.clone();
            let first = why.is_some() && rt.told != why;
            if first {
                rt.told = why.clone();
            }
            first
        };
        match why {
            Some(why) => {
                self.stop_proj(proj).await;
                if told {
                    self.notice(folder, "warn", format!("The code graph is not started in {}: {why}. Allow the folder in Settings, MCP servers, Code graph, if that is fine.", folder.display()));
                }
                Err(refusal_text(folder, &why))
            }
            None => Ok(Some(scan)),
        }
    }
}

fn refusal_text(folder: &Path, why: &str) -> String {
    format!("the code graph is not started in {}: {why}; the owner was told", folder.display())
}
