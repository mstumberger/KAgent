//! The engine's side of the checks (workflows.md section 16): which commands wait for the owner when a run starts, his approval, the
//! run of the checks after an implementer round (approval looked up again, folder confined, environment scrubbed), the facts for the
//! reviewer and the stack.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::facts::{CheckOutcome, CheckResult};
use super::run::{CheckRunner, RunSpec};
use super::{command_problem, file_hash, ApprovalStore, CheckCommand};
use crate::workflow::definition::{Definition, Role};
use crate::workflow::engine::{Engine, EngineError};
use crate::workflow::gitrun::Git;
use crate::workflow::worker::Stop;
use crate::workflow::model::{EngineCheckLine, EngineChecks, PendingCheck, Run, RunState, Task};

/// Variables of the daemon's environment a check gets, when they are set (section 16.4). Nothing else, but the check's own `env`.
pub const ALLOWED_ENV: [&str; 21] = [
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "TMPDIR", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "GOPATH", "GOROOT", "GOCACHE", "GOMODCACHE", "JAVA_HOME", "NVM_DIR", "PYENV_ROOT", "VIRTUAL_ENV", "PNPM_HOME",
];

/// The environment of a check: the allowed names and the check's own, from `source`; never a `KAGENT_` name or one that looks like a
/// secret, whatever the lists say.
pub fn scrubbed_env(extra: &[String], source: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for name in ALLOWED_ENV.iter().map(|s| s.to_string()).chain(extra.iter().cloned()) {
        if super::env_name_problem(&name).is_some() || out.iter().any(|(k, _)| *k == name) {
            continue;
        }
        if let Some(v) = source(&name) {
            out.push((name, v));
        }
    }
    out
}

/// What a pending command looks like on the card.
fn pending_of(c: &CheckCommand, project: &str) -> PendingCheck {
    PendingCheck { name: c.name.clone(), argv: c.argv.clone(), cwd: c.cwd.clone(), timeout: c.timeout, env: c.env.clone(), required: c.required, hash: c.hash(), files: c.named_files(Path::new(project)) }
}

/// The run's entry of the stack (13.9): the checks of the task's last round with checks.
pub fn engine_checks(t: &Task) -> Option<EngineChecks> {
    let (_, results) = t.last_checks()?;
    let passed = results.iter().filter(|r| r.passed()).count() as u32;
    Some(EngineChecks {
        run: results.len() as u32,
        passed,
        failed: results.len() as u32 - passed,
        commit: results.first().and_then(|r| r.commit.clone()).unwrap_or_default(),
        lines: results.iter().map(|r| EngineCheckLine { name: r.name.clone(), required: r.required, outcome: r.outcome }).collect(),
    })
}

/// The folder a task's checks run in: its worktree, else the project.
fn task_folder(run: &Run, task: &Task) -> String {
    task.worktree.as_ref().map_or_else(|| run.project.clone(), |w| w.path.clone())
}

impl Engine {
    /// Where the owner's approvals are (`<config>/check-approvals.json`, never in a project).
    pub fn set_approvals(&self, store: Arc<ApprovalStore>) {
        *self.approvals.lock().unwrap() = Some(store);
    }

    pub fn approvals(&self) -> Option<Arc<ApprovalStore>> {
        self.approvals.lock().unwrap().clone()
    }

    /// The seam of section 16.4 (tests, and the sandboxed runner of H9).
    pub fn set_check_runner(&self, runner: Arc<dyn CheckRunner>) {
        *self.check_runner.lock().unwrap() = runner;
    }

    /// The checks of `def` that are not approved for `project`. An unattended start with any of them is refused (section 16.3).
    pub(crate) fn pending_checks(&self, def: &Definition, project: &str, attended: bool) -> Result<Vec<PendingCheck>, EngineError> {
        if def.checks.is_empty() {
            return Ok(Vec::new());
        }
        let store = self.approvals().ok_or_else(|| EngineError::Invalid("check approvals are not available: a run with checks cannot start".into()))?;
        let pending: Vec<PendingCheck> = store.pending(project, &def.checks).into_iter().map(|c| pending_of(c, project)).collect();
        if !pending.is_empty() && !attended {
            return Err(EngineError::Conflict(format!(
                "the check commands of workflow {} are not approved for this project ({} of {}): start the run from the Runs page once to approve them",
                def.name,
                pending.len(),
                def.checks.len()
            )));
        }
        Ok(pending)
    }

    /// The owner approves the commands the card of a run showed (`hashes`, exactly that set); the run then starts as it would have.
    pub fn approve_checks(self: &Arc<Self>, id: &str, hashes: &[String]) -> Result<Run, EngineError> {
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        if run.state != RunState::AwaitingChecks {
            return Err(EngineError::Conflict("the run does not wait for check commands to be approved".into()));
        }
        let mut shown: Vec<&str> = run.pending_checks.iter().map(|p| p.hash.as_str()).collect();
        let mut given: Vec<&str> = hashes.iter().map(String::as_str).collect();
        shown.sort_unstable();
        given.sort_unstable();
        given.dedup();
        if shown != given {
            return Err(EngineError::Conflict("the commands changed: read the card again".into()));
        }
        let store = self.approvals().ok_or_else(|| EngineError::Failed("check approvals are not available".into()))?;
        let checks: Vec<CheckCommand> = run.definition.checks.iter().filter(|c| shown.contains(&c.hash().as_str())).cloned().collect();
        store.approve(&run.project, &checks, self.now()).map_err(|e| EngineError::Failed(format!("the approvals could not be saved: {e}")))?;
        let planned = run.definition.step(Role::Planner).is_some();
        let moved = self.modify(id, |r| {
            if r.state != RunState::AwaitingChecks {
                return false;
            }
            r.pending_checks.clear();
            r.state = if planned && r.tasks.is_empty() { RunState::Planning } else { RunState::Working };
            r.reason = String::new();
            true
        })?;
        if moved {
            self.spawn_driver(id);
        }
        Ok(self.get(id).expect("the run exists"))
    }

    /// Run the definition's checks for `task` after its round `round` (section 16.4). The run was stopped or paused meanwhile:
    /// interrupted; a check cut by Stop all fails the task (a cut check is no result).
    pub(in crate::workflow) async fn run_checks(self: &Arc<Self>, run: &Run, task: &Task, round: u32, cancel: &CancellationToken) -> Result<Vec<CheckResult>, Stop> {
        let folder = task_folder(run, task);
        let worktree = task.worktree.is_some();
        let (commit, dirty) = {
            let f = folder.clone();
            tokio::task::spawn_blocking(move || {
                let git = Git::new(&f);
                let commit = git.ok("rev-parse", &["HEAD"]).ok().filter(|c| c.len() >= 7 && c.chars().all(|c| c.is_ascii_hexdigit()));
                let dirty = !worktree && commit.is_some() && git.ok("status", &["--porcelain"]).is_ok_and(|s| !s.trim().is_empty());
                (commit, dirty)
            })
            .await
            .unwrap_or((None, false))
        };
        let store = self.approvals();
        let runner = self.check_runner.lock().unwrap().clone();
        let mut out = Vec::new();
        for c in &run.definition.checks {
            let mut r = CheckResult { name: c.name.clone(), argv: c.argv.clone(), cwd: c.cwd.clone(), required: c.required, outcome: CheckOutcome::Error, exit_code: None, signal: None, seconds: 0.0, commit: commit.clone(), dirty, head: String::new(), tail: String::new(), bytes: 0, truncated: false, scripts_changed: Vec::new(), reason: String::new() };
            // The approval is looked up again: a revoked or changed command does not run (fail closed).
            let Some(approval) = store.as_ref().and_then(|s| s.find(&run.project, c)) else {
                r.outcome = CheckOutcome::NotApproved;
                r.reason = "not approved for this project (revoked or changed)".into();
                out.push(r);
                continue;
            };
            if let Some(why) = command_problem(&c.argv) {
                r.outcome = CheckOutcome::Refused;
                r.reason = why;
                out.push(r);
                continue;
            }
            let dir = match confined(&folder, c.cwd.as_deref()) {
                Ok(d) => d,
                Err(why) => {
                    r.outcome = CheckOutcome::Refused;
                    r.reason = why;
                    out.push(r);
                    continue;
                }
            };
            r.scripts_changed = approval.files.iter().filter(|f| file_hash(&Path::new(&folder).join(&f.path)).as_deref() != Some(f.sha256.as_str())).map(|f| f.path.clone()).collect();
            let env = scrubbed_env(&c.env, |k| std::env::var(k).ok());
            // A program named by a relative path (`./check.sh`) is the one in the check's folder, whatever the daemon's own folder is.
            let mut argv = c.argv.clone();
            if argv[0].contains('/') && !argv[0].starts_with('/') {
                argv[0] = dir.join(&argv[0]).to_string_lossy().to_string();
            }
            let spec = RunSpec { argv, dir, env, timeout: Duration::from_secs(c.timeout as u64) };
            let token = cancel.child_token();
            let live = self.agent.checks.add(token.clone());
            let got = runner.run(spec, token).await;
            drop(live);
            r.outcome = got.outcome.unwrap_or(CheckOutcome::Error);
            (r.exit_code, r.signal, r.seconds, r.head, r.tail, r.bytes, r.truncated, r.reason) = (got.exit_code, got.signal, got.seconds, got.head, got.tail, got.bytes, got.truncated, got.error);
            let cut = r.outcome == CheckOutcome::Cancelled;
            out.push(r);
            if cancel.is_cancelled() {
                return Err(Stop::Interrupted);
            }
            if cut {
                return Err(Stop::Failed(format!("the check \"{}\" was stopped (Stop all)", c.name)));
            }
        }
        tracing::info!(run = %run.id, task = %task.id, round, "checks: {}", super::facts::summary_line(&out));
        Ok(out)
    }

    /// The reviewer's block of facts for the task's latest round, with the check-related files it changed (section 16.5).
    pub(in crate::workflow) async fn checks_for_reviewer(self: &Arc<Self>, run: &Run, task: &Task) -> String {
        let Some(results) = task.rounds.last().map(|r| r.checks.clone()).filter(|c| !c.is_empty()) else { return String::new() };
        let named: Vec<String> = self.approvals().map(|s| s.list().into_iter().filter(|a| a.project == run.project).flat_map(|a| a.files.into_iter().map(|f| f.path)).collect()).unwrap_or_default();
        let changed: Vec<String> = match task.worktree.clone() {
            Some(tree) => tokio::task::spawn_blocking(move || Git::new(&tree.path).ok("diff", &["--name-only", "--no-renames", &tree.base_sha]).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()).await.unwrap_or_default(),
            None => crate::workflow::relative_files(&run.project, &task.changed_files),
        };
        let related: Vec<String> = changed.into_iter().filter(|p| super::facts::related(p, &named)).take(40).collect();
        super::facts::for_reviewer(&results, &related)
    }
}

/// `folder` joined with `cwd`, canonicalised, and still inside `folder` (a symlink that leads out is refused).
pub fn confined(folder: &str, cwd: Option<&str>) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(folder).map_err(|e| format!("the task's folder cannot be read: {e}"))?;
    let dir = match cwd {
        Some(c) => std::fs::canonicalize(root.join(c)).map_err(|_| format!("the folder '{c}' is not there"))?,
        None => root.clone(),
    };
    if !dir.starts_with(&root) || !dir.is_dir() {
        return Err(format!("the folder '{}' leads outside the task's folder", cwd.unwrap_or(".")));
    }
    Ok(dir)
}
