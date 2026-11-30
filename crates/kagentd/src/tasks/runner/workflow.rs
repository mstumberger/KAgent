//! The run of a scheduled workflow (workflows.md section 12.4): no model turn, the engine starts a run and the task ends. The run goes
//! on by itself, like one started on the board.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::super::store::{RunStatus, Task};
use super::{Outcome, Runner};

/// What a start of a scheduled workflow came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// A run was started: its id.
    Run(String),
    /// Nothing was started, and why (a run of this schedule is still going).
    Skipped(String),
}

/// What a task of kind `workflow` calls.
#[async_trait]
pub trait WorkflowStarter: Send + Sync {
    /// Start a run of the task's workflow; an `Err` is a run of the task that failed, with the sentence that says why.
    async fn start(&self, task: &Task) -> Result<Started, String>;
}

impl Runner {
    pub(super) async fn workflow(&self, task: &Task, token: &CancellationToken) -> Outcome {
        let Some(starter) = &self.workflows else { return Outcome::failed("no workflows are available in this daemon".into(), None) };
        tokio::select! {
            r = starter.start(task) => match r {
                Ok(Started::Run(id)) => Outcome { status: RunStatus::Ok, result: format!("started {id}"), session: None },
                Ok(Started::Skipped(why)) => Outcome { status: RunStatus::Ok, result: format!("skipped: {why}"), session: None },
                Err(e) => Outcome::failed(e, None),
            },
            () = token.cancelled() => Outcome { status: RunStatus::Cancelled, result: "cancelled".into(), session: None },
        }
    }
}
