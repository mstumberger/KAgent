//! The run of a built-in check (health.md section 9.3): no turn and no model, a function of the daemon that answers with the line of the run.

use std::time::Duration;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::super::store::{RunStatus, Task};
use super::{Outcome, Runner};

/// What a built-in task of kind `health` runs.
#[async_trait]
pub trait CheckRunner: Send + Sync {
    /// The result line of the run; an `Err` is a run that failed.
    async fn run(&self, task: &Task) -> Result<String, String>;
}

impl Runner {
    /// The run ends with the check, with a cancel (the kill switch, "Cancel"), or at its time limit.
    pub(super) async fn check(&self, task: &Task, limit: Duration, token: &CancellationToken) -> Outcome {
        let Some(check) = &self.checks else { return Outcome::failed("no health check is available in this daemon".into(), None) };
        tokio::select! {
            r = check.run(task) => match r {
                Ok(line) => Outcome { status: RunStatus::Ok, result: line, session: None },
                Err(e) => Outcome::failed(e, None),
            },
            () = token.cancelled() => Outcome { status: RunStatus::Cancelled, result: "cancelled".into(), session: None },
            () = tokio::time::sleep(limit) => Outcome { status: RunStatus::Timeout, result: format!("timed out after {} minutes", task.timeout_min), session: None },
        }
    }
}
