//! One task tried by several workers (workflows.md section 22): a comparison is a record and 2 to 4 candidates, each an ordinary run of
//! one task from the same base, with the same checks, budget and reviewer. The reviewer is not told who made a candidate (`blind.rs`);
//! the facts are shown side by side (`facts.rs`). Nothing is scored, ranked or merged.

mod advance;
pub mod estimate;
pub mod blind;
pub mod facts;
mod keep;
mod start;
mod store;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::budget::Limits;
use super::definition::{Definition, Kind};
use super::model::{PendingCheck, RunBase};
pub use start::CompareRequest;
pub use store::CompareStore;

/// The most candidates, and the fewest.
pub const MAX_CANDIDATES: usize = 4;
pub const MIN_CANDIDATES: usize = 2;
/// The labels, in the order candidates start.
pub const LABELS: [&str; MAX_CANDIDATES] = ["A", "B", "C", "D"];

/// What a candidate's run carries: the comparison and its neutral label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareTag {
    pub comparison: String,
    pub label: String,
}

/// What `start_inner` takes for a candidate: its own definition, the comparison's base and its tag.
pub struct CandidateInit {
    pub definition: Definition,
    pub base: RunBase,
    pub tag: CompareTag,
}

/// A worker the owner configured: a subagent profile with a model ref (a route too) or none, or a coder profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerSpec {
    pub kind: Kind,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl WorkerSpec {
    /// For a sentence: `profile` or `profile (model)`.
    pub fn word(&self) -> String {
        match &self.model {
            Some(m) => format!("{} ({m})", self.profile),
            None => self.profile.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateState {
    /// Waiting for a free slot (`workflows.maxRuns`).
    Queued,
    Started,
    /// Stopped before it ever had a run.
    Stopped,
    /// Its run could not be made.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub label: String,
    pub worker: WorkerSpec,
    #[serde(default)]
    pub run: Option<String>,
    pub state: CandidateState,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareState {
    AwaitingChecks,
    Running,
    Done,
    Stopped,
}

impl CompareState {
    /// Blocks a second comparison of the project (section 22.7).
    pub fn is_open(self) -> bool {
        matches!(self, Self::AwaitingChecks | Self::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub id: String,
    pub project: String,
    pub workflow: String,
    /// The definition as it was; each candidate's is a copy with its own worker (section 22.1).
    pub definition: Definition,
    pub goal: String,
    pub title: String,
    pub base: RunBase,
    /// What every candidate may use, merged over the definition's task limits.
    pub budget: Limits,
    pub candidates: Vec<Candidate>,
    /// The label the owner keeps: a label and nothing else.
    #[serde(default)]
    pub kept: Option<String>,
    #[serde(default)]
    pub pending_checks: Vec<PendingCheck>,
    #[serde(default)]
    pub awaiting_checks: bool,
    #[serde(default)]
    pub stopped: bool,
    /// The daemon restarted with candidates still queued: they start after Continue.
    #[serde(default)]
    pub halted: bool,
    #[serde(default)]
    pub reason: String,
    /// The Paired device that started it by hand (remote.md section 10.2), and with it every candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<crate::audit::remote::RemoteOrigin>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Comparison {
    pub fn candidate(&self, label: &str) -> Option<&Candidate> {
        self.candidates.iter().find(|c| c.label == label)
    }
}
