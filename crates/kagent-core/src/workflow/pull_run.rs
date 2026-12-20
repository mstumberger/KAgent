//! The engine's side of the pull request step (workflows.md section 30.9): the owner's answer to a pull request card. No forge is built
//! in this version, so an approval answers "no forge is set up" with the command for the owner; a no is kept.

use std::sync::Arc;

use super::engine::{Engine, EngineError};
use super::forge::{self, Forge};
use super::model::Run;

impl Engine {
    /// The forge that opens pull requests: none in this version (no adapter is built; the fake one lives in the tests).
    pub(super) fn forge(&self) -> Option<Arc<dyn Forge>> {
        None
    }

    /// The owner's answer to the pull request card of `task` (`POST /api/runs/:id/pulls/:task`, the owner's route only).
    pub async fn answer_pull(self: &Arc<Self>, id: &str, task: &str, fingerprint: &str, approve: bool) -> Result<Run, EngineError> {
        let _one = self.push_lock.lock().await;
        let run = self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))?;
        let (snapshot, task_id, fp, forge) = (run.clone(), task.to_string(), fingerprint.to_string(), self.forge());
        let (entry, lines) = tokio::task::spawn_blocking(move || forge::answer(&snapshot, &task_id, &fp, approve, forge.as_deref()))
            .await
            .map_err(|e| EngineError::Failed(format!("the pull request stopped: {e}")))?
            .map_err(EngineError::Conflict)?;
        if let Some(audit) = self.agent.audit() {
            for (kind, data) in lines {
                if let Err(e) = audit.append(kind, &run.run_session, data) {
                    tracing::warn!("the pull request could not be written to the audit log: {e}");
                }
            }
        }
        self.modify(id, |r| {
            if let Some(slot) = r.pushes.iter_mut().find(|e| e.task == task) {
                slot.pull_request = Some(entry.clone());
            }
        })?;
        self.get(id).ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))
    }
}
