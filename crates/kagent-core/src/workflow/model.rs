//! What a run is (workflows.md section 3): the states, the tasks, the findings, the questions and the messages. All of it is
//! stored in `run.json` (camelCase) and is what the API answers.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::definition::Definition;
use super::usage::Totals;

mod review;
mod task;

pub use review::{EngineCheckLine, EngineChecks, Finding, PendingCheck, ProgressStep, Round, Severity, StepStatus, Verdict};
pub use task::{CommitLine, Park, PlannerPark, RunBase, StackEntry, Task, TaskState, TaskTree, WorkerRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Planning,
    AwaitingApproval,
    /// The definition's check commands wait for the owner's approval for this project (workflows.md section 16.3).
    AwaitingChecks,
    Working,
    Paused,
    /// No worker runs and a task waits for a usage limit to reset (workflows.md section 13).
    Parked,
    Done,
    Stopped,
    Failed,
}

impl RunState {
    pub fn is_final(self) -> bool {
        matches!(self, Self::Done | Self::Stopped | Self::Failed)
    }

    /// Counts against `workflows.maxRuns`.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Planning | Self::AwaitingApproval | Self::AwaitingChecks | Self::Working)
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Planning => "planning",
            Self::AwaitingApproval => "awaiting approval",
            Self::AwaitingChecks => "waiting for check approval",
            Self::Working => "working",
            Self::Paused => "paused",
            Self::Parked => "parked",
            Self::Done => "done",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Queued,
    Delivered,
    Expired,
}

/// A message of the orchestrator to a worker (workflows.md section 4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub task: String,
    pub text: String,
    pub state: Delivery,
    pub at: DateTime<Utc>,
    #[serde(default)]
    pub delivered_at: Option<DateTime<Utc>>,
    /// The file of a long text, relative to the run's folder.
    #[serde(default)]
    pub file: Option<String>,
    /// The owner's exact words the orchestrator relayed with this message (workflows.md section 25.5), kept apart from its own `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionState {
    /// Asked; the Brain may answer.
    Open,
    /// The owner has to answer (a card on the board).
    Escalated,
    Answered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub task: String,
    pub text: String,
    #[serde(default)]
    pub options: Vec<String>,
    pub blocking: bool,
    pub state: QuestionState,
    pub asked_at: DateTime<Utc>,
    #[serde(default)]
    pub answer: Option<String>,
    /// `brain` or `owner`.
    #[serde(default)]
    pub answered_by: Option<String>,
    /// The owner's exact words the orchestrator relayed with its answer (workflows.md section 25.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDoc {
    pub summary: String,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub workflow: String,
    /// The definition as it was when the run started.
    pub definition: Definition,
    pub project: String,
    pub goal: String,
    pub title: String,
    pub state: RunState,
    #[serde(default)]
    pub reason: String,
    /// The conversation that started the run (the Brain that answers questions), if any.
    #[serde(default)]
    pub origin_session: Option<String>,
    /// The session the workers are children of.
    pub run_session: String,
    /// The key of KAgent's ticket for the run (tickets.md section 9).
    #[serde(default)]
    pub ticket: Option<String>,
    #[serde(default)]
    pub plan_summary: String,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// The planner's session, while the plan can still be sent back.
    #[serde(default)]
    pub planner_session: Option<String>,
    /// What the owner said when he rejected the plan, for the planner.
    #[serde(default)]
    pub feedback: Option<String>,
    /// Plans the owner rejected.
    #[serde(default)]
    pub rejections: u32,
    /// The scheduled task that started the run (workflows.md section 12.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    #[serde(default)]
    pub report: String,
    /// The earliest reset of the parked tasks that wake by themselves (kept by the engine, workflows.md section 13.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked_until: Option<DateTime<Utc>>,
    /// Set while the run is `parked` because its planner ended on a usage limit (workflows.md section 13.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planner_park: Option<PlannerPark>,
    /// How often the planner parked in this run.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub planner_parks: u32,
    /// The commit the first worktree was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<RunBase>,
    /// The branches of the run in stack order, written when the run ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<StackEntry>,
    /// Which task branches would not merge cleanly (workflows.md section 20): facts, nothing was merged.
    #[serde(default, skip_serializing_if = "super::conflict::Conflicts::is_empty")]
    pub conflicts: super::conflict::Conflicts,
    /// What every worker of the run used, the planner's too (workflows.md section 14).
    #[serde(default)]
    pub usage: Totals,
    /// Of that, what the planner used (it has no task).
    #[serde(default)]
    pub planner_usage: Totals,
    /// While `awaiting_checks`: the commands the owner is asked to approve (workflows.md section 16.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_checks: Vec<PendingCheck>,
    /// The limits the owner raised (workflows.md section 17.6), not written into the definition.
    #[serde(default, skip_serializing_if = "super::budget::Raised::is_empty")]
    pub raised: super::budget::Raised,
    /// What the flow that started this run had left of its run budget then (flows.md section 2.7).
    #[serde(default, skip_serializing_if = "super::budget::Limits::is_none")]
    pub cap: super::budget::Limits,
    /// Limits an answer or a stream went past (section 17.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub over: Vec<super::budget::Over>,
    /// The thresholds (70 %, 90 %) of a limit that were announced (section 17.12), so a restart does not announce them again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warned: Vec<super::budget_warn::Warned>,
    /// Set when the run is a candidate of a comparison (workflows.md section 22): which, and its neutral label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<super::compare::CompareTag>,
    /// The run's branch of a team and the tasks joined into it, in order (workflows.md section 26.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined: Option<super::join::RunJoined>,
    /// The branch of a self build of the desk (factory.md section 10.7): its first task's worktree is on it. Checked by
    /// `worktree::valid_self_branch` when the run starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_branch: Option<String>,
    /// What the run ran with, written when it started (workflows.md section 28); none for a run of before they were recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<super::pins::Pins>,
    /// What the run's workers' commands run in (workflows.md section 29.8), written when a worker starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_sandbox: Option<super::sandbox_worker::WorkerSandbox>,
    /// The push step's entries, one per task branch (workflows.md section 30.8): the card, its state and what KAgent pushed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pushes: Vec<super::push_step::PushEntry>,
    /// The push address recorded when the run started, before any worker ran (section 30.6); none without a push step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_address: Option<super::push::PushAddress>,
    /// The build of a ticket the owner said go to, recorded at its start (factory.md section 5.6). Absent in older run files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desk: bool,
    /// Set when the run is a replay of a backtest (workflows.md section 32.4): which, and the run it replays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backtest: Option<super::backtest::BacktestTag>,
    /// The Paired device that started the run by hand (remote.md section 10.2): behind its workers; the run stops when the device is revoked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<crate::audit::remote::RemoteOrigin>,
    /// The Paired devices that wrote into a run others started (section 9.2): behind the calls of its workers; a revoke does not stop the run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<crate::audit::remote::RemoteOrigin>,
    /// The paths no worker of the run may change (workflows.md section 31): only ever added to (`Engine::protect_add`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<super::protect::Protected>,
    /// The protected paths of the project's folder when the run started: the one base of every task without a worktree (section 31.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protect_base: Option<super::protect_walk::Snapshot>,
    /// The trigger that started the run (triggers.md section 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<super::event::RunTrigger>,
    /// The event the run is about, a closed record: data, never instructions (triggers.md section 6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<super::event::Event>,
    /// Set when the run is a graph flow's (flows.md section 2.8): the flow, its nodes and where it stands. Absent in every other run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<super::flow::FlowRun>,
    /// The flow's run that started this one, and at which node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_node: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Run {
    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn task_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// The earliest reset among the parked tasks.
    pub fn earliest_park(&self) -> Option<DateTime<Utc>> {
        if let Some(p) = &self.planner_park {
            return p.until;
        }
        self.tasks.iter().filter(|t| t.state == TaskState::Parked).filter_map(|t| t.park.as_ref().and_then(|p| p.until)).min()
    }

    /// Tasks done and the total, for the event and the list.
    pub fn counts(&self) -> (usize, usize) {
        (self.tasks.iter().filter(|t| t.state == TaskState::Done).count(), self.tasks.len())
    }
}

/// The first line of the goal, at most 80 characters.
pub fn title_of(goal: &str) -> String {
    let line = goal.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("run");
    crate::agent::children::cut(line, 80).to_string()
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}
