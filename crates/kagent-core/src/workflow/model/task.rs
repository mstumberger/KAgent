//! The task part of a run: task states, workers, parks, the tree and the task itself (moved from model.rs).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::super::attempts::Attempt;
use super::super::checks::CheckResult;
use super::super::usage::Totals;
use super::review::{EngineChecks, Finding, ProgressStep, Round, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Waiting,
    Blocked,
    Implementing,
    InReview,
    /// Findings went back to the implementer (`round` says which round it is now).
    Changes,
    /// A worker ended on a usage limit: the task waits for the reset (`Task::park`, workflows.md section 13).
    Parked,
    /// A team's task passed its review and goes into the run's branch (workflows.md section 26.5): working, no worker runs.
    Joining,
    NeedsOwner,
    Done,
    Dropped,
    Failed,
    Stopped,
}

impl TaskState {
    pub fn is_final(self) -> bool {
        matches!(self, Self::Done | Self::Dropped | Self::Failed | Self::Stopped | Self::Blocked)
    }

    /// A worker of this task may be running.
    pub fn is_working(self) -> bool {
        matches!(self, Self::Implementing | Self::InReview | Self::Changes)
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Blocked => "blocked",
            Self::Implementing => "implementing",
            Self::InReview => "in review",
            Self::Changes => "changes requested",
            Self::Parked => "parked",
            Self::Joining => "joining",
            Self::NeedsOwner => "needs the owner",
            Self::Done => "done",
            Self::Dropped => "dropped",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// A worker of a task: its session (a subagent's), for the board to open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerRecord {
    pub role: String,
    pub session: String,
    pub round: u32,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    /// What this worker used (workflows.md section 14).
    #[serde(default)]
    pub usage: Totals,
    /// The attempt of the task it belongs to (section 15.1); 0 in a run written before attempts.
    #[serde(default)]
    pub attempt: u32,
    /// The model of its last answer, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The files it replaced that were there before it, from KAgent's own record (agents.md section 2b); never its own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<String>,
}

/// Why a task waits and until when (workflows.md section 13.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Park {
    /// What the tool or the provider said (cut, redacted by the worker's own path).
    pub reason: String,
    /// The reset, when it is known.
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
    pub since: DateTime<Utc>,
    /// The state the task goes back to.
    pub stage: TaskState,
    /// The task goes on by itself at the reset (`workflows.continueAfterLimit` when it parked).
    #[serde(default)]
    pub auto: bool,
    /// Set when the task waits for the owner because of a budget or a stall (workflows.md section 17.5): no wake time, no timer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<super::super::budget::Hold>,
}

/// Why a run waits while its planner is parked (workflows.md section 13.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannerPark {
    /// What the provider or the tool said.
    pub reason: String,
    /// The reset, when it is known.
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
    pub since: DateTime<Utc>,
    /// The run goes on by itself at the reset (`workflows.continueAfterLimit` when it parked).
    #[serde(default)]
    pub auto: bool,
}

/// The worktree and branch of a task (workflows.md section 13.6). Names are made from the run id and `n` only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskTree {
    /// The task's position in the approved plan, from 1.
    pub n: u32,
    pub path: String,
    pub branch: String,
    /// What the branch started from: the project's branch (`project`) or the branch of the task it depends on (`task`).
    pub base_branch: String,
    pub base_sha: String,
    pub base_kind: String,
    /// Dependencies with a branch of their own that are not in this one (KAgent never merges).
    #[serde(default)]
    pub also_depends: Vec<String>,
}

/// What the project was when the run made its first worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunBase {
    pub branch: String,
    pub sha: String,
    /// The project had uncommitted changes: the worktrees started without them.
    pub dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitLine {
    pub sha: String,
    pub subject: String,
}

/// One branch of the run's stack, as the report lists it (workflows.md section 13.9). Text from a worker is data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackEntry {
    pub order: u32,
    pub task: String,
    pub title: String,
    pub state: String,
    pub branch: String,
    pub base_branch: String,
    pub base_sha: String,
    pub base_kind: String,
    pub commits: Vec<CommitLine>,
    pub commit_count: u32,
    pub worktree: String,
    /// `present` or `removed`.
    pub worktree_state: String,
    /// What the worker said it checked (KAgent does not run the project's checks).
    pub verified: String,
    pub not_verified: String,
    #[serde(default)]
    pub also_depends: Vec<String>,
    /// The checks KAgent ran itself on the task's last round with checks (section 16.5), apart from what the worker said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_checks: Option<EngineChecks>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub done_when: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    /// A key of an outside tracker, as the planner gave it.
    #[serde(default)]
    pub ticket: Option<String>,
    /// The key of KAgent's own ticket for this task (tickets.md section 9).
    #[serde(default)]
    pub ka_ticket: Option<String>,
    pub state: TaskState,
    /// The round of the implementer now (0 before the first).
    #[serde(default)]
    pub round: u32,
    /// Rounds the owner added with `more_round`.
    #[serde(default)]
    pub extra_rounds: u32,
    #[serde(default)]
    pub accepted: bool,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub rounds: Vec<Round>,
    #[serde(default)]
    pub workers: Vec<WorkerRecord>,
    #[serde(default)]
    pub progress: Vec<ProgressStep>,
    /// Files the implementer changed (from its calls), for the reviewer and the board.
    #[serde(default)]
    pub changed_files: Vec<String>,
    /// The task's own worktree and branch (`isolation: worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<TaskTree>,
    /// Set while the task is `parked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub park: Option<Park>,
    /// How often the task parked in this run (workflows.md section 13.2).
    #[serde(default)]
    pub parks: u32,
    /// The task went on after a limit and its worker has not answered yet: the resumed worker is told so.
    #[serde(default)]
    pub after_limit: bool,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    /// What every worker of the task used, all attempts (workflows.md section 14).
    #[serde(default)]
    pub usage: Totals,
    /// The tries at the task (section 15.1).
    #[serde(default)]
    pub attempts: Vec<Attempt>,
    /// The model the owner picked for the role of a worker of this task, by role word (workflows.md section 17.6).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub models: std::collections::BTreeMap<String, String>,
    /// What to tell the worker that goes on after the owner raised a budget or continued a stalled task (section 17.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_line: Option<String>,
    /// New attempts the engine started by itself since the owner last decided (at most one, section 15.2).
    #[serde(default)]
    pub auto_retries: u32,
    /// `routine` or `hard` (workflows.md section 19): what picks the implementer's worker when the definition has two.
    #[serde(default)]
    pub class: super::super::class::TaskClass,
    /// Why the planner's `class` could not be read (it is `routine`): shown at the plan gate (workflows.md section 19.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_note: Option<String>,
    /// Who set the class: the planner, or the owner at the gate.
    #[serde(default)]
    pub class_by: super::super::class::ClassBy,
    /// The owner approved the plan: the class does not change any more (section 19.4).
    #[serde(default)]
    pub class_fixed: bool,
    /// Times the task parked for a usage limit, at a budget and stalled, by the role that was working: never reset (workflows.md section 18.4).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub parked: std::collections::BTreeMap<String, super::super::scorecard::ParkCount>,
    /// The round trips of the orchestrator and this task's worker since its last change (workflows.md section 25.3).
    #[serde(default, skip_serializing_if = "super::super::talk::Talk::is_empty")]
    pub talk: super::super::talk::Talk,
    /// The paths the task may change, relative to its folder (workflows.md section 25.6); `None`: not limited (as before OH-3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may_change: Option<Vec<String>>,
    /// What its worker may do; `None` with a write-set: `[edit, test]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<super::super::writeset::Action>>,
    /// Writes outside the write-set or the actions that were refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write_refusals: Vec<super::super::writeset::WriteRefusal>,
    /// The shared folder when the task's first round started, for the diff check (section 25.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<super::super::writeset_check::Baseline>,
    /// The run's protected paths when the first round of a task with a worktree started (section 31.3); kept for every round, so nothing not
    /// undone is accepted. A task in the project's folder has none: its base is the run's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protect_base: Option<super::super::protect_walk::Snapshot>,
    /// The changes of protected paths the owner's Accept was refused for and that were named: Accept again takes exactly these (31.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protect_named: Option<String>,
    /// The member a task of a team belongs to and its team history (workflows.md section 26.2); none without a team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<super::super::team::TaskTeam>,
}

impl Task {
    pub fn new(id: &str, title: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: String::new(),
            done_when: Vec::new(),
            depends_on: Vec::new(),
            files: Vec::new(),
            ticket: None,
            ka_ticket: None,
            state: TaskState::Waiting,
            round: 0,
            extra_rounds: 0,
            accepted: false,
            error: String::new(),
            rounds: Vec::new(),
            workers: Vec::new(),
            progress: Vec::new(),
            changed_files: Vec::new(),
            worktree: None,
            park: None,
            parks: 0,
            after_limit: false,
            started_at: None,
            ended_at: None,
            usage: Totals::default(),
            attempts: Vec::new(),
            models: Default::default(),
            resume_line: None,
            auto_retries: 0,
            class: Default::default(),
            class_note: None,
            class_by: Default::default(),
            class_fixed: false,
            parked: Default::default(),
            talk: Default::default(),
            may_change: None,
            actions: None,
            write_refusals: Vec::new(),
            baseline: None,
            protect_base: None,
            protect_named: None,
            team: None,
        }
    }

    /// The write-set and the actions of a task that has one (workflows.md section 25.6).
    pub fn write_set(&self) -> Option<(&[String], Vec<super::super::writeset::Action>)> {
        self.may_change.as_deref().map(|p| (p, self.actions.clone().unwrap_or_else(super::super::writeset::default_actions)))
    }

    /// The `should` findings of every round: they are listed in the run's report.
    pub fn should_findings(&self) -> Vec<&Finding> {
        self.rounds.iter().flat_map(|r| r.findings.iter()).filter(|f| f.severity == Severity::Should).collect()
    }

    /// The report of the latest round.
    pub fn last_report(&self) -> &str {
        self.rounds.last().map_or("", |r| r.report.as_str())
    }

    /// The checks of the latest round that ran any (workflows.md section 16.5), with its number.
    pub fn last_checks(&self) -> Option<(u32, &[CheckResult])> {
        self.rounds.iter().rev().find(|r| !r.checks.is_empty()).map(|r| (r.round, r.checks.as_slice()))
    }

    /// The findings that go back to the implementer (workflows.md section 27.5).
    pub fn open_findings(&self) -> Vec<&Finding> {
        super::super::findings::open(self)
    }
}
