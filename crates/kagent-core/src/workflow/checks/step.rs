//! The engine's side of the checks (workflows.md section 16): which commands wait for the owner when a run starts, his approval, the
//! run of the checks after an implementer round (approval looked up again, folder confined, environment scrubbed), the facts for the
//! reviewer and the stack.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::facts::{CheckOutcome, CheckResult};
use super::run::{CheckRunner, RunSpec, SandboxSpec};
use super::{command_problem, ApprovalStore, CheckCommand};
use crate::workflow::definition::{Definition, Role};
use crate::workflow::engine::{Engine, EngineError};
use crate::workflow::gitrun::Git;
use crate::workflow::protect_gate::Touched;
use crate::workflow::protect_run::not_read;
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
/// The card's key covers the command and the sandbox terms it will run under (section 23.5).
fn pending_of(c: &CheckCommand, project: &str, store: &ApprovalStore) -> PendingCheck {
    let terms = store.terms(project, c);
    PendingCheck { name: c.name.clone(), argv: c.argv.clone(), cwd: c.cwd.clone(), timeout: c.timeout, env: c.env.clone(), required: c.required, hash: store.key(project, c), files: c.covered_files(Path::new(project)), terms }
}

/// The checks of `checks` pending for `project` now, as the card shows them.
pub(crate) fn pending_now(store: &ApprovalStore, project: &str, checks: &[CheckCommand]) -> Vec<PendingCheck> {
    // A gate the project does not have is not asked about (section 16.9): nothing would run.
    let present: Vec<CheckCommand> = checks.iter().filter(|c| !super::gate::absent(c, Path::new(project))).cloned().collect();
    store.pending(project, &present).into_iter().map(|c| pending_of(c, project, store)).collect()
}

/// The owner's `hashes` against the card the run showed and against the commands pending NOW (the terms may have changed since the
/// card was made): the commands to approve, or the card made again and the refusal (section 23.5).
pub(crate) fn match_card(store: &ApprovalStore, project: &str, checks: &[CheckCommand], shown: &[PendingCheck], hashes: &[String]) -> Result<Vec<CheckCommand>, (Vec<PendingCheck>, String)> {
    let mut card: Vec<&str> = shown.iter().map(|p| p.hash.as_str()).collect();
    let mut given: Vec<&str> = hashes.iter().map(String::as_str).collect();
    card.sort_unstable();
    given.sort_unstable();
    given.dedup();
    let now = pending_now(store, project, checks);
    let mut current: Vec<&str> = now.iter().map(|p| p.hash.as_str()).collect();
    current.sort_unstable();
    if card != given {
        return Err((shown.to_vec(), "the commands changed: read the card again".into()));
    }
    if current != card {
        return Err((now, "the commands or their sandbox terms changed: read the card again".into()));
    }
    Ok(checks.iter().filter(|c| card.contains(&store.key(project, c).as_str())).cloned().collect())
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
        lines: results.iter().map(|r| EngineCheckLine { name: r.name.clone(), required: r.required, outcome: r.outcome, ran: r.ran_words() }).collect(),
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

    /// The sandbox of checks on this machine, as the engine's runner sees it (section 23.6); none: the runner has no sandbox.
    pub async fn sandbox_state(&self) -> Option<crate::sandbox::checks::State> {
        let runner = self.check_runner.lock().unwrap().clone();
        runner.sandbox_state().await
    }

    /// The checks of `def` that are not approved for `project`. An unattended start with any of them is refused (section 16.3).
    pub(crate) fn pending_checks(&self, def: &Definition, project: &str, attended: bool) -> Result<Vec<PendingCheck>, EngineError> {
        if def.checks.is_empty() {
            return Ok(Vec::new());
        }
        let store = self.approvals().ok_or_else(|| EngineError::Invalid("check approvals are not available: a run with checks cannot start".into()))?;
        let pending: Vec<PendingCheck> = pending_now(&store, project, &def.checks);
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
        let store = self.approvals().ok_or_else(|| EngineError::Failed("check approvals are not available".into()))?;
        let checks = match match_card(&store, &run.project, &run.definition.checks, &run.pending_checks, hashes) {
            Ok(c) => c,
            Err((card, why)) => {
                // The card is made again from what holds now, so the page shows what an approval would cover.
                let _ = self.modify(id, |r| {
                    let changed = r.pending_checks != card;
                    r.pending_checks = card.clone();
                    changed
                });
                return Err(EngineError::Conflict(why));
            }
        };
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
            // The walker of a flow that waits at a check node is still there.
            if let Ok(cell) = self.cell(id) {
                cell.wake.notify_one();
            }
        }
        Ok(self.get(id).expect("the run exists"))
    }

    /// Run the definition's checks for `task` after its round `round` (section 16.4). The run was stopped or paused meanwhile:
    /// interrupted; a check cut by Stop all fails the task (a cut check is no result). A check runs code the worker wrote, so the protected
    /// paths are looked at again: after each check that ran unsandboxed, and after the last of any kind (section 31.3). When one changed,
    /// no more checks run and it is returned beside the results so far.
    pub(in crate::workflow) async fn run_checks(self: &Arc<Self>, run: &Run, task: &Task, round: u32, cancel: &CancellationToken) -> Result<(Vec<CheckResult>, Touched), Stop> {
        let folder = task_folder(run, task);
        let worktree = task.worktree.is_some();
        let (commit, dirty) = {
            let f = folder.clone();
            tokio::task::spawn_blocking(move || {
                let git = Git::new(&f);
                let commit = git.ok("rev-parse", &["HEAD"]).ok().filter(|c| c.len() >= 7 && c.chars().all(|c| c.is_ascii_hexdigit()));
                // `status` can run a filter of the repository: the guard first; a folder it refuses is not called clean.
                let dirty = !worktree && commit.is_some() && (crate::workflow::worktree::guard(&git).is_err() || git.ok("status", &["--porcelain"]).is_ok_and(|s| !s.trim().is_empty()));
                (commit, dirty)
            })
            .await
            .unwrap_or((None, false))
        };
        let store = self.approvals();
        let runner = self.check_runner.lock().unwrap().clone();
        let mut out = Vec::new();
        for c in &run.definition.checks {
            let mut r = CheckResult { name: c.name.clone(), argv: c.argv.clone(), cwd: c.cwd.clone(), required: c.required, outcome: CheckOutcome::Error, exit_code: None, signal: None, seconds: 0.0, commit: commit.clone(), dirty, head: String::new(), tail: String::new(), bytes: 0, truncated: false, scripts_changed: Vec::new(), reason: String::new(), lines: Vec::new(), sandbox: None };
            // A project without the gate has none (section 16.9): nothing is approved, nothing runs, and it is no failure.
            let at = c.cwd.as_deref().map(|d| Path::new(&folder).join(d)).unwrap_or_else(|| Path::new(&folder).to_path_buf());
            if super::gate::absent(c, &at) {
                r.outcome = CheckOutcome::NoGate;
                r.reason = "the project has no scripts/gate.sh".into();
                out.push(r);
                continue;
            }
            // The approval is looked up again, under the terms that hold now: a revoked or changed command, or changed terms, do not
            // run (fail closed).
            let Some(approval) = store.as_ref().and_then(|s| s.find(&run.project, c)) else {
                r.outcome = CheckOutcome::NotApproved;
                r.reason = store.as_ref().map_or_else(|| "not approved for this project (revoked or changed)".into(), |s| s.why_not(&run.project, c));
                out.push(r);
                continue;
            };
            // A file the approval covers that the task changed (or removed, or turned into a way out) means the approval does not hold
            // for this task: the check does not run (section 29.10).
            r.scripts_changed = super::files::changed(&approval.files, Path::new(&folder));
            if !r.scripts_changed.is_empty() {
                r.outcome = CheckOutcome::NotApproved;
                r.reason = super::files::reason(&r.scripts_changed);
                out.push(r);
                continue;
            }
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
            let terms = approval.sandbox.clone().unwrap_or_else(super::Terms::unsandboxed);
            let sandbox = match sandbox_spec(store.as_deref(), &run.project, &folder, &terms) {
                Ok(Some(s)) => Some(SandboxSpec { read_only: self.protect_binds(&run.id, s.root.clone()).await?, ..s }),
                Ok(None) => None,
                Err(why) => {
                    r.outcome = CheckOutcome::Refused;
                    r.reason = why;
                    out.push(r);
                    continue;
                }
            };
            let env = scrubbed_env(&c.env, |k| std::env::var(k).ok());
            // A program named by a relative path (`./check.sh`) is the one in the check's folder, whatever the daemon's own folder is.
            let mut argv = c.argv.clone();
            if argv[0].contains('/') && !argv[0].starts_with('/') {
                argv[0] = dir.join(&argv[0]).to_string_lossy().to_string();
            }
            let spec = RunSpec { argv, dir, env, timeout: Duration::from_secs(c.timeout as u64), sandbox };
            let open = spec.sandbox.is_none();
            let token = cancel.child_token();
            let live = self.agent.checks.add(token.clone());
            let got = runner.run(spec, token).await;
            drop(live);
            r.outcome = got.outcome.unwrap_or(CheckOutcome::Error);
            (r.exit_code, r.signal, r.seconds, r.head, r.tail, r.bytes, r.truncated, r.reason, r.sandbox) = (got.exit_code, got.signal, got.seconds, got.head, got.tail, got.bytes, got.truncated, got.error, got.sandbox);
            if super::gate::is_gate(c) {
                r.lines = super::gate::lines_of(&r.head, &r.tail);
            }
            let cut = r.outcome == CheckOutcome::Cancelled;
            out.push(r);
            if cancel.is_cancelled() {
                return Err(Stop::Interrupted);
            }
            if cut {
                return Err(Stop::Failed(format!("the check \"{}\" was stopped (Stop all)", c.name)));
            }
            if open {
                let touched = self.protect_look(&run.id, &task.id).await.map_err(not_read)?;
                if !touched.is_empty() {
                    return Ok((out, touched));
                }
            }
        }
        let touched = self.protect_look(&run.id, &task.id).await.map_err(not_read)?;
        tracing::info!(run = %run.id, task = %task.id, round, "checks: {}", super::facts::summary_line(&out));
        Ok((out, touched))
    }

    /// The reviewer's block of facts for the task's latest round, with the check-related files it changed (section 16.5).
    pub(in crate::workflow) async fn checks_for_reviewer(self: &Arc<Self>, run: &Run, task: &Task) -> String {
        let Some(results) = task.rounds.last().map(|r| r.checks.clone()).filter(|c| !c.is_empty()) else { return String::new() };
        let named: Vec<String> = self.approvals().map(|s| s.list().into_iter().filter(|a| a.project == run.project).flat_map(|a| a.files.into_iter().map(|f| f.path)).collect()).unwrap_or_default();
        let (changed, note): (Vec<String>, Option<String>) = match task.worktree.clone() {
            Some(tree) => match tokio::task::spawn_blocking(move || changed_in_tree(&tree.path, &tree.base_sha)).await.unwrap_or_else(|_| Ok(Vec::new())) {
                Ok(c) => (c, None),
                Err(why) => (Vec::new(), Some(format!("The changed files of the worktree were not read: {why}"))),
            },
            None => (crate::workflow::relative_files(&run.project, &task.changed_files), None),
        };
        let related: Vec<String> = changed.into_iter().filter(|p| super::facts::related(p, &named)).take(40).collect();
        let facts = super::facts::for_reviewer(&results, &related);
        match note {
            Some(n) => format!("{facts}\n{n}"),
            None => facts,
        }
    }
}

/// The files the working tree of `path` changed against `base`. A diff of the working tree runs the clean filters: the guard first,
/// in that folder, and its refusal is the error (coders.md section 8.2).
pub(crate) fn changed_in_tree(path: &str, base: &str) -> Result<Vec<String>, String> {
    let git = Git::new(path);
    crate::workflow::worktree::guard(&git)?;
    Ok(git.ok("diff", &["--name-only", "--no-renames", base]).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default())
}

/// The sandbox of a check under `terms` (section 23.3): none when unsandboxed; the grants checked again now (a grant that moved refuses
/// the check, never a different folder).
fn sandbox_spec(store: Option<&ApprovalStore>, project: &str, folder: &str, terms: &super::Terms) -> Result<Option<SandboxSpec>, String> {
    if !terms.sandboxed() {
        return Ok(None);
    }
    let store = store.ok_or("check approvals are not available")?;
    let grants = store.grants_now(project, terms)?;
    let root = std::fs::canonicalize(folder).map_err(|e| format!("the task's folder cannot be read: {e}"))?;
    Ok(Some(SandboxSpec { root, grants, read_only: Vec::new(), network: terms.network, forbidden: store.forbidden().clone() }))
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
