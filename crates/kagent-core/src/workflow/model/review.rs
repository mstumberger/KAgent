//! The review part of a run: severities, findings, verdicts, rounds and the engine's own checks (moved from model.rs).

use serde::{Deserialize, Serialize};

use super::super::checks::{CheckOutcome, CheckResult};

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
    #[serde(default, skip_serializing_if = "super::super::findings::FindingBy::is_reviewer")]
    pub by: super::super::findings::FindingBy,
    /// The implementer's answer (section 27.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<super::super::findings::Answer>,
    /// Answers before the owner reopened it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<super::super::findings::Answer>,
    /// The id of the earlier finding it repeats (section 27.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeats: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<super::super::findings::Evidence>,
    /// Why it did not go back: a repeat of a declined finding without evidence the engine verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopened: Option<super::super::findings::Reopen>,
}

impl Finding {
    /// A finding of the engine (a failing check, a path outside the write-set, a join conflict).
    pub fn engine(file: String, line: u32, what: String, why: String) -> Self {
        Self { severity: Severity::Must, file, line, what, why, id: String::new(), by: super::super::findings::FindingBy::Engine, answer: None, earlier: Vec::new(), repeats: None, evidence: None, held: None, reopened: None }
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
    pub axes: Option<super::super::verdict::Axes>,
    /// The finding ids the implementer did not answer, when its return was refused (section 27.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers_missing: Vec<String>,
    /// KAgent's commit of this round in the task's worktree (section 27.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The test commands of the worker's own tool log in this round (section 27.7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ran: Vec<super::super::ladder::Ran>,
    /// The engine accepted the round and it went to review: set in `task::after_checks` only (workflows.md section 31.3).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accepted: bool,
}

impl Round {
    /// A round with only its number and the implementer's report.
    pub fn new(round: u32, report: String) -> Self {
        Self { round, report, verdict: None, findings: Vec::new(), checks: Vec::new(), axes: None, answers_missing: Vec::new(), commit: None, ran: Vec::new(), accepted: false }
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
    #[serde(default = "super::super::checks::Terms::unsandboxed")]
    pub terms: super::super::checks::Terms,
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
