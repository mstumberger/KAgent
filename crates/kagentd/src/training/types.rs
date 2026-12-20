//! The records of a run (training.md section 3): its config, its state, a cell of the plan, a sample and its verdict.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use super::sources_config::{CodeFolder, RunDataset};

/// The state of a run as the page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    /// Start's scan of the code and reading of the datasets, before the first stage (training.md section 18.3).
    Preparing,
    Generating,
    Validating,
    Training,
    Evaluating,
    Done,
    Paused,
    Failed,
    Cancelled,
}

impl RunState {
    /// A run that holds the one slot (training.md section 3).
    pub fn is_live(self) -> bool {
        matches!(self, Self::Preparing | Self::Generating | Self::Validating | Self::Training | Self::Evaluating)
    }

    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Cancelled)
    }
}

/// The stage a paused or failed run continues at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Generating,
    Validating,
    Training,
    Evaluating,
}

impl Stage {
    pub fn state(self) -> RunState {
        match self {
            Self::Generating => RunState::Generating,
            Self::Validating => RunState::Validating,
            Self::Training => RunState::Training,
            Self::Evaluating => RunState::Evaluating,
        }
    }

    pub fn next(self) -> Option<Stage> {
        match self {
            Self::Generating => Some(Self::Validating),
            Self::Validating => Some(Self::Training),
            Self::Training => Some(Self::Evaluating),
            Self::Evaluating => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum When {
    Now,
    Window,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BudgetConfig {
    /// The number of samples to keep, both splits.
    pub samples: u32,
    pub max_usd: Option<f64>,
    pub max_requests: Option<u32>,
    pub requests_per_minute: u32,
    pub concurrency: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunConfig {
    pub name: String,
    #[serde(default = "rust")]
    pub language: String,
    #[serde(default = "taxonomy_source")]
    pub sources: Vec<String>,
    /// The folders of the owner's code (training.md section 18.1).
    #[serde(default)]
    pub code: Vec<CodeFolder>,
    /// The percent of the teacher's train cells that carry an excerpt.
    #[serde(default)]
    pub code_share: u32,
    #[serde(default)]
    pub datasets: Vec<RunDataset>,
    pub teacher: String,
    pub budget: BudgetConfig,
    pub student: String,
    pub when: When,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub try_pipeline: bool,
}

fn rust() -> String {
    "rust".into()
}

fn taxonomy_source() -> Vec<String> {
    vec!["taxonomy".into()]
}

/// The `name` of a destination model: lower case, starts with a letter or a digit.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    first_ok && (2..=41).contains(&name.len()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

impl RunConfig {
    /// What does not depend on the machine: the shapes and ranges. The teacher's price and the student's fit are checked by the hub.
    pub fn validate(&self) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err(format!("the name \"{}\" is not valid: 2 to 41 characters, lower case letters, digits, . _ -, starting with a letter or a digit", self.name));
        }
        if self.language != "rust" {
            return Err(format!("no taxonomy is shipped for \"{}\": only rust", self.language));
        }
        super::sources_config::validate_sources(self)?;
        if !self.teacher.contains("::") {
            return Err("teacher is a model ref, <provider>::<model>".into());
        }
        let b = &self.budget;
        let (lo, hi) = if self.try_pipeline { (20, 20) } else { (10, 20_000) };
        if !(lo..=hi).contains(&b.samples) {
            return Err(format!("budget.samples is {lo} to {hi}, not {}", b.samples));
        }
        if !(1..=8).contains(&b.concurrency) {
            return Err(format!("budget.concurrency is 1 to 8, not {}", b.concurrency));
        }
        if !(1..=600).contains(&b.requests_per_minute) {
            return Err(format!("budget.requestsPerMinute is 1 to 600, not {}", b.requests_per_minute));
        }
        if b.max_usd.is_some_and(|u| !u.is_finite() || u <= 0.0 || u > 100_000.0) {
            return Err("budget.maxUsd is a number above 0".into());
        }
        if b.max_requests.is_some_and(|r| r == 0) {
            return Err("budget.maxRequests is at least 1".into());
        }
        if self.student.trim().is_empty() {
            return Err("student is required".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pause {
    /// `owner`, `budget-dollars`, `budget-requests`, `restart`, `environment`, `window`, `card`, `sandbox`.
    pub kind: String,
    pub message: String,
}

impl Pause {
    pub fn new(kind: &str, message: impl Into<String>) -> Self {
        Self { kind: kind.into(), message: message.into() }
    }

    /// A pause that ends by itself when the night starts or the card is free.
    pub fn is_automatic(&self) -> bool {
        matches!(self.kind.as_str(), "window" | "card")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Counts {
    /// Requests started (the repair pass counts).
    pub requests: u32,
    /// Samples kept, both splits.
    pub generated: u32,
    /// Answers dropped, by reason.
    pub dropped: BTreeMap<String, u32>,
    pub accepted: u32,
    pub rejected: u32,
    pub skipped: u32,
    /// Why samples were rejected or skipped, by reason.
    pub rejections: BTreeMap<String, u32>,
    pub train: u32,
    pub heldout: u32,
    /// The lines of `train.jsonl` and `heldout.jsonl` once validation is done.
    pub train_accepted: u32,
    pub heldout_accepted: u32,
    /// The answers checked so far, and how many there will be (two models, every task).
    pub evaluated: u32,
    pub to_evaluate: u32,
    /// Kept samples whose prompt carried an excerpt of the owner's code, and rows of datasets kept (training.md section 18).
    pub from_code: u32,
    pub imported: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spend {
    pub usd: f64,
    /// Answers whose cost was not known (no reported cost and no price).
    pub unpriced: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainProgress {
    pub step: u64,
    pub total: u64,
    pub loss: Option<f64>,
    pub checkpoint: Option<String>,
}

/// What the run made at its end: the files, the registration and the offer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelResult {
    pub dir: String,
    pub gguf: String,
    /// Its name in the local runtime: an Ollama name, or the preset id of KAgent's router (local-models.md section 13C.5).
    pub ollama_name: Option<String>,
    pub offered: bool,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[serde(default)]
    pub schema_version: u32,
    pub id: String,
    pub state: RunState,
    pub stage: Option<Stage>,
    pub pause: Option<Pause>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The `N` of `<name>-vN`.
    pub version: u32,
    #[serde(default)]
    pub counts: Counts,
    #[serde(default)]
    pub spend: Spend,
    #[serde(default)]
    pub train: TrainProgress,
    #[serde(default)]
    pub model: Option<ModelResult>,
    /// The datasets whose import is over (done or refused), written in the same update as their counts (training.md section 18.4).
    #[serde(default)]
    pub imported_datasets: Vec<String>,
}

/// One cell of the plan: what one request to the teacher asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub index: u32,
    pub concept: String,
    pub task_type: String,
    pub difficulty: String,
    pub domain: String,
    pub heldout: bool,
}

/// A sample the teacher wrote and that passed the schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub id: String,
    pub cell: Cell,
    pub instruction: String,
    pub solution: String,
    pub explanation: String,
    #[serde(default)]
    pub tests: String,
    pub hash: String,
    /// Empty for the taxonomy, `code`, or `dataset:<id>` (training.md section 18.1).
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Accepted,
    Rejected,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub id: String,
    pub outcome: Outcome,
    pub reason: String,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn test_config() -> RunConfig {
        RunConfig { name: "rust-coder-9b".into(), language: "rust".into(), sources: vec!["taxonomy".into()], code: Vec::new(), code_share: 0, datasets: Vec::new(), teacher: "p::big".into(), budget: BudgetConfig { samples: 100, max_usd: Some(5.0), max_requests: None, requests_per_minute: 30, concurrency: 2 }, student: "qwen2.5-coder-7b".into(), when: When::Window, seed: 7, try_pipeline: false }
    }

    #[test]
    fn a_good_config_is_valid_and_each_bad_field_is_named() {
        assert!(test_config().validate().is_ok());
        let mut c = test_config();
        c.name = "Rust Coder".into();
        assert!(c.validate().unwrap_err().contains("name"));
        let mut c = test_config();
        c.budget.concurrency = 9;
        assert!(c.validate().unwrap_err().contains("concurrency"));
        let mut c = test_config();
        c.budget.max_usd = Some(0.0);
        assert!(c.validate().unwrap_err().contains("maxUsd"));
        let mut c = test_config();
        c.teacher = "gpt".into();
        assert!(c.validate().unwrap_err().contains("teacher"));
        let mut c = test_config();
        c.language = "python".into();
        assert!(c.validate().unwrap_err().contains("python"));
        let mut c = test_config();
        c.try_pipeline = true;
        assert!(c.validate().unwrap_err().contains("samples"), "the tiny run is 20 samples");
    }

    #[test]
    fn a_typo_in_a_config_fails_loudly() {
        let text = serde_json::to_string(&test_config()).unwrap().replace("\"seed\"", "\"sed\"");
        assert!(serde_json::from_str::<RunConfig>(&text).is_err());
    }

    #[test]
    fn the_stages_follow_each_other_and_only_four_states_are_live() {
        assert_eq!(Stage::Generating.next(), Some(Stage::Validating));
        assert_eq!(Stage::Evaluating.next(), None);
        assert!(RunState::Training.is_live() && !RunState::Paused.is_live() && !RunState::Failed.is_live());
        assert!(Pause::new("window", "").is_automatic() && !Pause::new("owner", "").is_automatic());
    }
}
