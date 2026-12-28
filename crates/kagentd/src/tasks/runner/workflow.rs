//! The run of a scheduled workflow (workflows.md section 12.4): no model turn, the engine starts a run and the task ends. The run goes
//! on by itself, like one started on the board.

use std::collections::HashMap;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::super::store::policy::{Last, Other, Word};
use super::super::store::{RunStatus, Task};
use super::{Outcome, Runner};

/// What a start of a scheduled workflow came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// A run was started: its id.
    Run(String),
    /// Nothing was started, and why (a run of this schedule is still going).
    Skipped(String),
    /// Nothing was started: the workflow is gone or invalid. The run of the task failed.
    NotUsable(String),
}

/// What a task of kind `workflow` calls.
#[async_trait]
pub trait WorkflowStarter: Send + Sync {
    /// Start a run of the task's workflow; an `Err` is a run of the task that failed, with the sentence that says why.
    async fn start(&self, task: &Task) -> Result<Started, String>;
    /// The run of this schedule that is not final: its id, and what to say about it.
    fn going(&self, _task: &Task) -> Option<(String, String)> {
        None
    }
    /// The last run of this schedule.
    fn last(&self, _task: &Task) -> Option<Last> {
        None
    }
}

impl Runner {
    /// What runs outside the store, for the claim.
    pub(crate) fn others(&self) -> HashMap<String, Other> {
        let Some(starter) = &self.workflows else { return HashMap::new() };
        self.store.workflow_tasks().into_iter().map(|t| (t.id.clone(), Other { going: starter.going(&t), last: starter.last(&t) })).collect()
    }

    pub(super) async fn workflow(&self, task: &Task, token: &CancellationToken) -> Outcome {
        let Some(starter) = &self.workflows else { return Outcome::failed("no workflows are available in this daemon".into(), None) };
        tokio::select! {
            r = starter.start(task) => match r {
                Ok(Started::Run(id)) => Outcome { status: RunStatus::Ok, result: format!("started {id}"), session: None },
                Ok(Started::Skipped(why)) => {
                    let run = why.split_whitespace().next().filter(|w| w.starts_with("run_")).map(str::to_string);
                    self.store.note_running(&task.id, Word::Overlap, &why, run, (self.now)());
                    Outcome { status: RunStatus::Ok, result: format!("skipped: {why}"), session: None }
                }
                Ok(Started::NotUsable(why)) => {
                    self.store.note_running(&task.id, Word::NotUsable, &why, None, (self.now)());
                    Outcome::failed(why, None)
                }
                Err(e) => {
                    self.store.note_running(&task.id, Word::Refused, &e, None, (self.now)());
                    Outcome::failed(e, None)
                }
            },
            () = token.cancelled() => Outcome { status: RunStatus::Cancelled, result: "cancelled".into(), session: None },
        }
    }
}
