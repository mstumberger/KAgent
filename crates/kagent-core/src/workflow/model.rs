//! What a run is (workflows.md section 3): the states, the tasks, the findings, the questions and the messages. All of it is
//! stored in `run.json` (camelCase) and is what the API answers.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::attempts::Attempt;
use super::checks::{CheckOutcome, CheckResult};
use super::definition::Definition;
use super::usage::Totals;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Must,
    Should,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub severity: Severity,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub line: u32,
    pub what: String,
    #[serde(default)]
    pub why: String,
    /// The engine's id in the task (`f1`, ...; workflows.md section 27.1); empty in a run written before OH-4.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "super::findings::FindingBy::is_reviewer")]
    pub by: super::findings::FindingBy,
    /// The implementer's answer (section 27.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<super::findings::Answer>,
    /// Answers before the owner reopened it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<super::findings::Answer>,
    /// The id of the earlier finding it repeats (section 27.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeats: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<super::findings::Evidence>,
    /// Why it did not go back: a repeat of a declined finding without evidence the engine verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopened: Option<super::findings::Reopen>,
}

impl Finding {
    /// A finding of the engine (a failing check, a path outside the write-set, a join conflict).
    pub fn engine(file: String, line: u32, what: String, why: String) -> Self {
        Self { severity: Severity::Must, file, line, what, why, id: String::new(), by: super::findings::FindingBy::Engine, answer: None, earlier: Vec::new(), repeats: None, evidence: None, held: None, reopened: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Changes,
}

/// One round of a task: what the implementer reported and what the reviewer said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub round: u32,
    pub report: String,
    #[serde(default)]
    pub verdict: Option<Verdict>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// The checks KAgent ran after this round (workflows.md section 16.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckResult>,
    /// The reviewer's three axes (workflows.md section 27.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<super::verdict::Axes>,
    /// The finding ids the implementer did not answer, when its return was refused (section 27.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers_missing: Vec<String>,
    /// KAgent's commit of this round in the task's worktree (section 27.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The test commands of the worker's own tool log in this round (section 27.7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ran: Vec<super::ladder::Ran>,
}

impl Round {
    /// A round with only its number and the implementer's report.
    pub fn new(round: u32, report: String) -> Self {
        Self { round, report, verdict: None, findings: Vec::new(), checks: Vec::new(), axes: None, answers_missing: Vec::new(), commit: None, ran: Vec::new() }
    }
}

/// A check command of the run's definition that waits for the owner's approval for the run's project (workflows.md section 16.3):
/// what the card lists verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCheck {
    pub name: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    pub timeout: u32,
    #[serde(default)]
    pub env: Vec<String>,
    pub required: bool,
    pub hash: String,
    /// The files of the project the command names (hashed when approved).
    #[serde(default)]
    pub files: Vec<String>,
    /// How it will run: the sandbox terms the approval covers (workflows.md section 23.5).
    #[serde(default = "super::checks::Terms::unsandboxed")]
    pub terms: super::checks::Terms,
}

/// The checks of the engine as one entry of the stack (workflows.md section 16.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineChecks {
    pub run: u32,
    pub passed: u32,
    pub failed: u32,
    pub commit: String,
    pub lines: Vec<EngineCheckLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineCheckLine {
    pub name: String,
    pub required: bool,
    pub outcome: CheckOutcome,
    /// How it ran (workflows.md section 23.7): "ran in a sandbox without network", "ran unsandboxed as the owner" ...
    #[serde(default)]
    pub ran: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressStep {
    pub title: String,
    pub status: StepStatus,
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
    pub hold: Option<super::budget::Hold>,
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
    pub class: super::class::TaskClass,
    /// Why the planner's `class` could not be read (it is `routine`): shown at the plan gate (workflows.md section 19.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_note: Option<String>,
    /// Who set the class: the planner, or the owner at the gate.
    #[serde(default)]
    pub class_by: super::class::ClassBy,
    /// The owner approved the plan: the class does not change any more (section 19.4).
    #[serde(default)]
    pub class_fixed: bool,
    /// Times the task parked for a usage limit, at a budget and stalled, by the role that was working: never reset (workflows.md section 18.4).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub parked: std::collections::BTreeMap<String, super::scorecard::ParkCount>,
    /// The round trips of the orchestrator and this task's worker since its last change (workflows.md section 25.3).
    #[serde(default, skip_serializing_if = "super::talk::Talk::is_empty")]
    pub talk: super::talk::Talk,
    /// The paths the task may change, relative to its folder (workflows.md section 25.6); `None`: not limited (as before OH-3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may_change: Option<Vec<String>>,
    /// What its worker may do; `None` with a write-set: `[edit, test]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<super::writeset::Action>>,
    /// Writes outside the write-set or the actions that were refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write_refusals: Vec<super::writeset::WriteRefusal>,
    /// The shared folder when the task's first round started, for the diff check (section 25.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<super::writeset_check::Baseline>,
    /// The member a task of a team belongs to and its team history (workflows.md section 26.2); none without a team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<super::team::TaskTeam>,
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
            team: None,
        }
    }

    /// The write-set and the actions of a task that has one (workflows.md section 25.6).
    pub fn write_set(&self) -> Option<(&[String], Vec<super::writeset::Action>)> {
        self.may_change.as_deref().map(|p| (p, self.actions.clone().unwrap_or_else(super::writeset::default_actions)))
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
        super::findings::open(self)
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
