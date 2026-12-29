//! Machine research (coders.md section 14): a Claude Code run with no project, whose only tools are KAgent's read-only tools through
//! `kagentd mcp`, with a token that lives as long as the run. Security work. This file makes and removes what one run needs: its empty
//! folder, its run token and the 0600 file the MCP server reads it from, the MCP configuration; the switch and the day's cap.

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::Coders;

/// The shipped research profile.
pub const PROFILE: &str = "claude-research";
/// The name of KAgent's MCP server in the run's configuration: the tool names are `mcp__kagent__<tool>`.
pub const SERVER: &str = "kagent";
/// The tools of the server the run may call (facts file section 6), as `--allowedTools` names them.
pub const ALLOWED: [&str; 4] = ["mcp__kagent__kagent_status", "mcp__kagent__kagent_diagnose", "mcp__kagent__kagent_tools", "mcp__kagent__kagent_call"];
/// The tools of the server the run never gets (`--disallowedTools`): they stay out of Claude's context even if the server lists them.
pub const DISALLOWED: [&str; 4] = ["mcp__kagent__kagent_propose", "mcp__kagent__kagent_apply", "mcp__kagent__kagent_undo", "mcp__kagent__kagent_changes"];
/// The time limit of one MCP call, in ms (the server entry's `timeout`).
pub const CALL_TIMEOUT_MS: u64 = 120_000;
/// What the report of a run that hit a usage limit tells the chat model (the plan's decision 3).
pub const LIMIT_ADVICE: &str = "Tell the owner Claude Code's limit and when it resets, then do the research with agent_run (profile explore) instead, and say so.";

/// The run tokens of the agent routes: minted for one run, dead when it ends (agent-integration.md section 2.1).
pub trait RunTokens: Send + Sync {
    fn mint(&self, run: &str) -> String;
    fn revoke(&self, run: &str);
}

impl RunTokens for crate::agent_api::AgentApi {
    fn mint(&self, run: &str) -> String {
        self.tokens.runs.mint(run)
    }
    fn revoke(&self, run: &str) {
        self.tokens.runs.revoke(run);
    }
}

/// What one research run has while it runs. Dropped at its end, however it ends: the token is revoked, its file and the folder removed.
pub struct Run {
    coders: Arc<Coders>,
    pub id: String,
    pub folder: PathBuf,
    pub mcp_config: PathBuf,
    /// For the redactor of the run's output only.
    pub token: String,
}

impl Drop for Run {
    fn drop(&mut self) {
        end(&self.coders, &self.id);
    }
}

/// `<data>/research/<run id>.token`.
pub fn token_file(data: &Path, run: &str) -> PathBuf {
    data.join("research").join(format!("{run}.token"))
}

/// Where the run folders are: `$XDG_RUNTIME_DIR/kagent/research`, or `<temp>/kagent-<uid>/research`.
pub fn default_root() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute()) {
        Some(run) => run.join("kagent").join("research"),
        None => std::env::temp_dir().join(format!("kagent-{}", unsafe_uid())).join("research"),
    }
}

fn unsafe_uid() -> u32 {
    std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap_or(0)
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

fn private_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    kagent_core::atomic::write_with(path, bytes, kagent_core::atomic::Options::PRIVATE).map_err(|e| format!("{}: {e}", path.display()))
}

/// The MCP configuration of a run (facts file section 6): one stdio server, KAgent's, whose `env` names the token FILE.
pub fn mcp_json(server: &Path, token_file: &Path, extra_env: &[(String, String)]) -> serde_json::Value {
    let mut env = serde_json::Map::new();
    env.insert(crate::agent_cli::token::ENV_FILE.into(), json!(token_file.display().to_string()));
    for (k, v) in extra_env {
        env.insert(k.clone(), json!(v));
    }
    json!({"mcpServers": {SERVER: {"type": "stdio", "command": server.display().to_string(), "args": ["mcp"], "env": env, "timeout": CALL_TIMEOUT_MS}}})
}

/// Start what a run needs, or why it cannot start. Nothing is left behind when this fails.
pub fn begin(coders: &Arc<Coders>, run: &str) -> Result<Run, String> {
    let tokens = coders.run_tokens.get().cloned().ok_or("machine research is not available in this process (no agent routes)")?;
    if run.is_empty() || !run.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("a research run needs a plain run id".into());
    }
    let folder = coders.research_root().join(run);
    let token_file = token_file(&coders.data, run);
    let mcp_config = folder.join("mcp.json");
    let token = tokens.mint(run);
    // From here every failure is cleaned up by the guard's drop.
    let guard = Run { coders: coders.clone(), id: run.to_string(), folder: folder.clone(), mcp_config: mcp_config.clone(), token: token.clone() };
    private_dir(&folder).map_err(|e| format!("the research folder {}: {e}", folder.display()))?;
    if let Some(dir) = token_file.parent() {
        private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    private_file(&token_file, token.as_bytes())?;
    let config = mcp_json(&coders.mcp_server(), &token_file, &coders.research_server_env());
    private_file(&mcp_config, config.to_string().as_bytes())?;
    Ok(guard)
}

/// The end of a run: its token is dead, its file and its folder are gone. Safe to call twice.
pub fn end(coders: &Coders, run: &str) {
    if let Some(tokens) = coders.run_tokens.get() {
        tokens.revoke(run);
    }
    let _ = std::fs::remove_file(token_file(&coders.data, run));
    if !run.is_empty() {
        let _ = std::fs::remove_dir_all(coders.research_root().join(run));
    }
}

/// Daemon start: a run of an earlier daemon cannot be going on. Every leftover token file and run folder is deleted. How many.
pub fn recover(coders: &Coders) -> usize {
    let mut n = 0;
    for dir in [coders.data.join("research"), coders.research_root()] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let gone = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            if gone.is_ok() {
                n += 1;
            }
        }
    }
    n
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Count {
    day: String,
    count: u32,
}

fn count_path(data: &Path) -> PathBuf {
    data.join("coders").join("research-count.json")
}

/// Research runs started on `day` (another day counts 0).
pub fn count(data: &Path, day: NaiveDate) -> u32 {
    std::fs::read(count_path(data)).ok().and_then(|b| serde_json::from_slice::<Count>(&b).ok()).filter(|c| c.day == day.to_string()).map_or(0, |c| c.count)
}

/// One more research run on `day`.
pub fn add_count(data: &Path, day: NaiveDate) -> Result<(), String> {
    let next = Count { day: day.to_string(), count: count(data, day) + 1 };
    let path = count_path(data);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    private_file(&path, &serde_json::to_vec(&next).map_err(|e| e.to_string())?)
}

/// Why a research run cannot start now: the switch, the day's cap (counts nothing).
pub fn refusal(coders: &Coders) -> Option<String> {
    let cfg = coders.settings();
    if !cfg.research {
        return Some("machine research by Claude Code is off (coders.research): the owner switches it on in Settings -> Coding agents -> Review and research".into());
    }
    let used = count(&coders.data, coders.today());
    (used >= cfg.research_per_day).then(|| format!("{used} research runs today, the most coders.researchPerDay allows: research it tomorrow, or raise the cap"))
}
