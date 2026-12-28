//! The engine gives each worker its box (workflows.md section 29, security work): the task's folder, the project's policy as it is
//! when the worker starts, the deny list of the approvals store, the sandbox's state through the engine's check runner (read only when
//! a command needs it), and the ear for "no sandbox", recorded once on the run. The run keeps what its workers' commands run in
//! (`Run.workerSandbox`) for its page.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use serde::{Deserialize, Serialize};

use super::checks::SandboxMode;
use super::engine::Engine;
use super::model::Run;
use crate::sandbox::checks::State;
use crate::sandbox::grants::Forbidden;
use crate::sandbox::worker::{Commands, Missing, StateSource, WorkerBox};

/// What a run's workers' commands run in (section 29.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerSandbox {
    pub mode: SandboxMode,
    /// The workers' commands may reach the network.
    #[serde(default)]
    pub network: bool,
    /// The coders run in the files-only box.
    #[serde(default)]
    pub coders: bool,
    /// Not sandboxed because the project has approvals from before the sandbox.
    #[serde(default)]
    pub legacy: bool,
    /// A command was refused for a missing sandbox: the reason, kept once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// The run page's words (section 29.8).
pub fn words(ws: &WorkerSandbox) -> String {
    let mut out = match (ws.mode, ws.network, ws.legacy) {
        (SandboxMode::Sandboxed, false, _) => "Workers' commands: in a sandbox without network".to_string(),
        (SandboxMode::Sandboxed, true, _) => "Workers' commands: in a sandbox with network".to_string(),
        (SandboxMode::Unsandboxed, _, true) => "Workers' commands: not sandboxed until you set this project's sandbox (approved before the sandbox existed)".to_string(),
        (SandboxMode::Unsandboxed, _, false) => "Workers' commands: not sandboxed: the project is set to Not sandboxed".to_string(),
    };
    out.push_str(if ws.coders { "; coding agents: files-only sandbox" } else { "; coding agents: not sandboxed" });
    out
}

impl Engine {
    /// The box of a worker of `run` for `task` (empty: the planner, who works in the project). Records the run's facts.
    pub(super) fn worker_box(self: &Arc<Self>, run: &Run, task: &str) -> WorkerBox {
        let folder = run.task(task).and_then(|t| t.worktree.as_ref()).map_or_else(|| run.project.clone(), |w| w.path.clone());
        let root = std::fs::canonicalize(&folder).unwrap_or_else(|_| PathBuf::from(&folder));
        let project = std::fs::canonicalize(&run.project).unwrap_or_else(|_| PathBuf::from(&run.project));
        // Without an approvals store (never in the daemon) the box is sandboxed with nothing granted: fail closed.
        let (effective, forbidden) = match self.approvals() {
            Some(store) => (Some(store.effective(&run.project)), store.forbidden().clone()),
            None => (None, Forbidden::of_this_user(&[])),
        };
        let (commands, coder_files, facts) = match &effective {
            Some(e) if e.policy.mode == SandboxMode::Unsandboxed => (Commands::Unsandboxed, e.policy.coder_sandbox, WorkerSandbox { mode: SandboxMode::Unsandboxed, network: false, coders: e.policy.coder_sandbox, legacy: e.legacy, missing: None }),
            Some(e) => (
                Commands::Sandboxed { grants: e.policy.grants.iter().map(PathBuf::from).collect(), network: e.policy.worker_network },
                e.policy.coder_sandbox,
                WorkerSandbox { mode: SandboxMode::Sandboxed, network: e.policy.worker_network, coders: e.policy.coder_sandbox, legacy: false, missing: None },
            ),
            None => (Commands::Sandboxed { grants: Vec::new(), network: false }, false, WorkerSandbox { mode: SandboxMode::Sandboxed, network: false, coders: false, legacy: false, missing: None }),
        };
        self.note_worker_sandbox(&run.id, facts);
        let me: Weak<Engine> = Arc::downgrade(self);
        let state: StateSource = Arc::new(move || {
            let me = me.clone();
            Box::pin(async move {
                match me.upgrade() {
                    Some(engine) => engine.sandbox_state().await.unwrap_or_else(|| State::unavailable("the engine's check runner has no sandbox")),
                    None => State::unavailable("the workflow engine has stopped"),
                }
            })
        });
        let (me, id) = (Arc::downgrade(self), run.id.clone());
        let missing: Missing = Arc::new(move |why: &str| {
            if let Some(engine) = me.upgrade() {
                engine.note_missing_sandbox(&id, why);
            }
        });
        WorkerBox { root, project, commands, coder_files, forbidden, state, missing: Some(missing), protected: Some(self.protected_of(&run.id)) }
    }

    /// The run's facts of its workers' sandbox, refreshed when a worker starts; a missing sandbox once recorded stays.
    fn note_worker_sandbox(&self, run_id: &str, mut facts: WorkerSandbox) {
        let _ = self.modify(run_id, |r| {
            facts.missing = r.worker_sandbox.as_ref().and_then(|w| w.missing.clone());
            let changed = r.worker_sandbox.as_ref() != Some(&facts);
            r.worker_sandbox = Some(facts);
            changed
        });
    }

    /// A worker's command was refused because there is no sandbox: the reason, recorded the first time only (section 29.5).
    pub(super) fn note_missing_sandbox(&self, run_id: &str, why: &str) {
        let _ = self.modify(run_id, |r| match r.worker_sandbox.as_mut() {
            Some(w) if w.missing.is_none() => {
                w.missing = Some(crate::agent::children::cut(why, 300).to_string());
                true
            }
            _ => false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_says_how_the_workers_commands_run() {
        let mut ws = WorkerSandbox { mode: SandboxMode::Sandboxed, network: false, coders: false, legacy: false, missing: None };
        assert_eq!(words(&ws), "Workers' commands: in a sandbox without network; coding agents: not sandboxed");
        ws.network = true;
        ws.coders = true;
        assert_eq!(words(&ws), "Workers' commands: in a sandbox with network; coding agents: files-only sandbox");
        let open = WorkerSandbox { mode: SandboxMode::Unsandboxed, network: false, coders: false, legacy: false, missing: None };
        assert_eq!(words(&open), "Workers' commands: not sandboxed: the project is set to Not sandboxed; coding agents: not sandboxed");
        assert!(words(&WorkerSandbox { legacy: true, ..open }).contains("not sandboxed until you set this project's sandbox (approved before the sandbox existed)"));
    }
}
