//! The run of the self queue (factory.md section 10.1): no turn and no model of its own; the daemon's self queue reviews the week and plans,
//! and the run ends with its one line. Nothing is built.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::super::store::{RunStatus, Task};
use super::{Outcome, Runner};

/// What the built-in task of kind `self` runs.
#[async_trait]
pub trait SelfJob: Send + Sync {
    /// The result line of the weekend's run; an `Err` is a run that did nothing, with why (off, ran already this weekend).
    async fn weekend(&self, task: &Task) -> Result<String, String>;
}

impl Runner {
    /// The run ends with the job or with a cancel (the kill switch, "Cancel"); it has no time limit of its own (each plan has its own).
    pub(super) async fn self_queue(&self, task: &Task, token: &CancellationToken) -> Outcome {
        let Some(job) = &self.self_job else { return Outcome::failed("no self queue is available in this daemon".into(), None) };
        tokio::select! {
            r = job.weekend(task) => match r {
                Ok(line) => Outcome { status: RunStatus::Ok, result: line, session: None },
                Err(e) => Outcome { status: RunStatus::Ok, result: format!("skipped: {e}"), session: None },
            },
            () = token.cancelled() => Outcome { status: RunStatus::Cancelled, result: "cancelled".into(), session: None },
        }
    }
}
