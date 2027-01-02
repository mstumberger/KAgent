//! A step that is a coding agent (workflows.md section 2, coders.md section 12): checked when the run starts, and started through
//! `Agent::start_coder` as a child of the run's session, so the queue, the limit, Stop and the board's worker card are the same as
//! for a subagent. A coder cannot be told something while it works (steering.md section 2a), so a message of the mailbox never
//! reaches it, and a second round starts a new run with the findings in its first message.

use std::path::PathBuf;
use std::sync::Arc;

use super::definition::{Definition, Kind, Role, WorkerRef};
use super::engine::{Engine, EngineError};
use super::worker::Stop;
use crate::agent::children::{CoderMode, CoderProfile, CoderRequest};

impl Engine {
    /// The coder profile a worker names, with the rules of a workflow: a planner and a reviewer change nothing (a `plan`
    /// profile), and no profile that skips the tool's own checks.
    pub(super) fn coder_profile_for(&self, role: Role, worker: &WorkerRef) -> Result<CoderProfile, String> {
        self.coder_profile_pinned(role, worker, None)
    }

    /// The same, from the profile a run recorded when there is one (workflows.md section 28).
    pub(super) fn coder_profile_pinned(&self, role: Role, worker: &WorkerRef, pins: Option<&super::pins::Pins>) -> Result<CoderProfile, String> {
        // Today's profile decides what the coder may do; a run's pins give only its model (workflows.md section 28).
        let today = self.agent.coder_profile(&worker.profile).ok_or_else(|| format!("no coding agent profile '{}'", worker.profile))?;
        let profile = pins.map_or(today.clone(), |p| p.coder_today(today));
        if profile.skip_permissions {
            return Err(format!("the profile '{}' skips the tool's own permission checks: a workflow never runs one", profile.name));
        }
        if profile.mode == CoderMode::Research {
            return Err(format!("the profile '{}' researches this machine: a workflow never runs a research profile (it has no project)", profile.name));
        }
        if matches!(role, Role::Planner | Role::Reviewer) && profile.mode != CoderMode::Plan {
            return Err(format!("the {} step names '{}': a {} cannot change anything, so it needs a `plan` profile", role.word(), profile.name, role.word()));
        }
        Ok(profile)
    }

    /// Before a run starts: every coder step names a profile that fits its role, and its tool can run (installed, supported).
    /// A run that would fail at its first worker is refused here, with the words of the page (the install link).
    pub(super) fn check_coders(&self, def: &Definition) -> Result<(), EngineError> {
        for (i, step) in def.steps.iter().enumerate() {
            let Some(worker) = step.worker.as_ref().filter(|w| w.kind == Kind::Coder) else { continue };
            let profile = self.coder_profile_for(step.role, worker).map_err(|e| EngineError::Invalid(format!("steps[{i}].worker: {e}")))?;
            let launcher = self.agent.coder_launcher().ok_or_else(|| EngineError::Invalid("coding agents are not available in this process".into()))?;
            launcher.available(&profile).map_err(|e| EngineError::Invalid(format!("the {} step needs {}: {e}", step.role.word(), profile.name)))?;
        }
        // The implementer's second worker (workflows.md section 19.2) is checked the same way.
        if let Some(h) = def.step(Role::Implementer).and_then(|s| s.hard.as_ref()).filter(|h| h.worker.kind == Kind::Coder) {
            let profile = self.coder_profile_for(Role::Implementer, &h.worker).map_err(|e| EngineError::Invalid(format!("the implementer step's hard worker: {e}")))?;
            let launcher = self.agent.coder_launcher().ok_or_else(|| EngineError::Invalid("coding agents are not available in this process".into()))?;
            launcher.available(&profile).map_err(|e| EngineError::Invalid(format!("the implementer step's hard worker needs {}: {e}", profile.name)))?;
        }
        Ok(())
    }

    /// Start the coder of a step, with the model the step names (none: the profile's): its session (a child of the run's session), or why it did not start.
    pub(super) async fn start_coder_worker(self: &Arc<Self>, role: Role, worker: &WorkerRef, model: Option<String>, run: &super::model::Run, no_digest: bool, project: &str, description: String, prompt: String, created: Box<dyn FnOnce(&str) + Send>) -> Result<String, Stop> {
        let profile = self.coder_profile_pinned(role, worker, run.pins.as_ref()).map_err(|e| Stop::Failed(format!("the {} could not start: {e}", role.word())))?;
        let request = CoderRequest { parent: run.run_session.clone(), description, prompt, profile, project: PathBuf::from(project), model, resume: None, isolation: Default::default(), no_digest };
        match self.agent.start_coder_tagged(request, Some(created)).await {
            Ok(view) => Ok(view.id),
            Err(e) => Err(Stop::Failed(format!("the {} could not start: {e:#}", role.word()))),
        }
    }
}
