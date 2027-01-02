//! A workflow definition (workflows.md section 2): parsed from the YAML subset with `deny_unknown_fields`, then checked. Every
//! message names the field ("steps[1].parallel: ...").

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::checks::CheckCommand;

pub const MAX_STEPS: usize = 8;
pub const MAX_PARALLEL: u32 = 8;
pub const DEFAULT_MAX_ROUNDS: u32 = 3;
pub const MAX_ROUNDS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Planner,
    Implementer,
    Reviewer,
    Orchestrator,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::Implementer => "implementer",
            Self::Reviewer => "reviewer",
            Self::Orchestrator => "orchestrator",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Subagent,
    Coder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct WorkerRef {
    pub kind: Kind,
    pub profile: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    Owner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForEach {
    Task,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Do {
    Summary,
    /// Push each done task's branch, on the owner's approval of each push (workflows.md section 30).
    Push,
    /// Open a pull request for each pushed branch, on the owner's approval (section 30.9).
    PullRequest,
}

impl Do {
    pub fn word(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Push => "push",
            Self::PullRequest => "pull_request",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    Owner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct OnChanges {
    pub back_to: String,
    pub max_rounds: u32,
    pub then: Then,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub role: Role,
    #[serde(default)]
    pub worker: Option<WorkerRef>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub gate: Option<Gate>,
    #[serde(default)]
    pub for_each: Option<ForEach>,
    #[serde(default)]
    pub parallel: Option<u32>,
    #[serde(default)]
    pub on_changes: Option<OnChanges>,
    #[serde(default)]
    pub r#do: Option<Do>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub isolation: Option<String>,
    /// What the workers of this role are checked against in place of the task default (workflows.md section 17.2).
    #[serde(default, skip_serializing_if = "super::budget::Limits::is_none")]
    pub budget: super::budget::Limits,
    /// The implementer's second worker, for tasks of the class `hard` (workflows.md section 19.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hard: Option<super::class::HardWorker>,
    /// `required`: every task of the plan has a `may_change`, enforced by the engine (workflows.md section 25.6). Implementer only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_set: Option<String>,
    /// A task's `actions` may include `commit` (section 25.6). Implementer only; absent: no worker commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<bool>,
    /// The NAME of the remote a `do: push` step pushes to (workflows.md section 30.4); default `origin`. Never a URL or a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// The paths no worker of the run may change (workflows.md section 31). Implementer only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protect: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    pub description: String,
    pub steps: Vec<Step>,
    /// The project's check commands the engine runs after each implementer round (workflows.md section 16). Owner-only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckCommand>,
    /// What a run and a task may use, and the stall limit (workflows.md section 17). Owner-only.
    #[serde(default, skip_serializing_if = "super::budget::Budget::is_empty")]
    pub budget: super::budget::Budget,
    /// The roster (workflows.md section 26.1): the members the planner assigns tasks to. Empty: one worker per role, as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub team: Vec<super::team::Member>,
    /// Made from a graph flow (flows.md section 2.8): an implementer step per worker node, and the worker of a task is the step with its id.
    /// No file and no form can set it: `parse` and `from_json` do not know the field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_node: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct Raw {
    name: String,
    description: String,
    steps: Vec<Value>,
    #[serde(default)]
    checks: Option<Vec<Value>>,
    #[serde(default)]
    budget: Option<Value>,
    #[serde(default)]
    team: Option<Vec<Value>>,
}

/// `^[a-z0-9][a-z0-9-]{0,63}$`
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64 && chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A model ref: `<providerId>::<modelId>`.
pub fn valid_model_ref(model: &str) -> bool {
    model.split_once("::").is_some_and(|(p, m)| !p.trim().is_empty() && !m.trim().is_empty())
}

/// The model name of a coding agent, the word it gets as `--model`: `^[A-Za-z0-9][A-Za-z0-9._:/@+-]{0,99}$`, so it cannot start
/// with `-` and cannot be read as a flag (coders.md section 3.2). Only the shape: the tool decides what a name means.
pub fn valid_coder_model(model: &str) -> bool {
    let mut chars = model.chars();
    model.len() <= 100 && chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) && chars.all(|c| c.is_ascii_alphanumeric() || "._:/@+-".contains(c))
}

/// Why `model` is not one a coding-agent step may name (workflows.md section 2.1).
pub(super) fn coder_model_problem(model: &str) -> Option<String> {
    let shown: String = model.chars().take(120).flat_map(char::escape_debug).collect();
    if model.contains("::") {
        return Some(format!("'{shown}' is a model ref of KAgent's providers (<providerId>::<modelId>): a coding agent takes its tool's own model name"));
    }
    (!valid_coder_model(model)).then(|| format!("'{shown}' is not a model name of a coding agent: letters, digits and . _ : / @ + - only, at most 100, starting with a letter or digit"))
}

impl Definition {
    /// Read a file: the YAML, the types, then `check`. `stem` is the file name without `.yaml`.
    pub fn parse(text: &str, stem: &str, known_profile: &dyn Fn(Kind, &str) -> bool) -> Result<Self, String> {
        let value = super::yaml::parse(text)?;
        let raw: Raw = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let mut steps = Vec::new();
        for (i, step) in raw.steps.into_iter().enumerate() {
            steps.push(serde_json::from_value::<Step>(step).map_err(|e| format!("steps[{i}]: {e}"))?);
        }
        let checks = parse_checks(raw.checks.unwrap_or_default())?;
        let budget = parse_budget(raw.budget)?;
        let team = super::team::parse_team(raw.team.unwrap_or_default())?;
        let def = Self { name: raw.name, description: raw.description, steps, checks, budget, team, per_node: false };
        if def.name != stem {
            return Err(format!("name: `{}` must equal the file name `{stem}`", def.name));
        }
        def.check(known_profile)?;
        Ok(def)
    }

    fn index(&self, id: &str) -> usize {
        self.steps.iter().position(|s| s.id == id).unwrap_or(0)
    }

    pub fn step(&self, role: Role) -> Option<&Step> {
        self.steps.iter().find(|s| s.role == role)
    }

    /// Rounds an implementation may take before the owner decides.
    pub fn max_rounds(&self) -> u32 {
        self.step(Role::Reviewer).and_then(|s| s.on_changes.as_ref()).map_or(DEFAULT_MAX_ROUNDS, |o| o.max_rounds)
    }

    /// How many implementers may run at once.
    pub fn parallel(&self) -> u32 {
        self.step(Role::Implementer).and_then(|s| s.parallel).unwrap_or(1)
    }

    /// Does each task work in its own git worktree (workflows.md section 13.6)?
    pub fn isolated(&self) -> bool {
        self.step(Role::Implementer).is_some_and(|s| s.isolation.as_deref() == Some("worktree"))
    }

    /// Must every task have a write-set (workflows.md section 25.6)?
    pub fn write_sets(&self) -> bool {
        self.step(Role::Implementer).is_some_and(|s| s.write_set.as_deref() == Some("required"))
    }

    /// May a task's actions include `commit`?
    pub fn workers_commit(&self) -> bool {
        self.step(Role::Implementer).is_some_and(|s| s.commit == Some(true))
    }

    /// The step with `do: <d>`, if any.
    pub fn doing(&self, d: Do) -> Option<&Step> {
        self.steps.iter().find(|s| s.r#do == Some(d))
    }

    /// Does the owner approve the plan?
    pub fn gated(&self) -> bool {
        self.step(Role::Planner).is_some_and(|s| s.gate == Some(Gate::Owner))
    }
}

/// The `checks` of a file or of the form's JSON, each with its index in a serde error (`checks[1]: unknown field ...`).
pub(super) fn parse_checks(raw: Vec<Value>) -> Result<Vec<CheckCommand>, String> {
    raw.into_iter().enumerate().map(|(i, c)| serde_json::from_value::<CheckCommand>(c).map_err(|e| format!("checks[{i}]: {e}"))).collect()
}

/// The `budget` of a file or of the form's JSON (`budget: unknown field ...`).
pub(super) fn parse_budget(raw: Option<Value>) -> Result<super::budget::Budget, String> {
    match raw {
        None | Some(Value::Null) => Ok(Default::default()),
        Some(v) => serde_json::from_value(v).map_err(|e| format!("budget: {e}")),
    }
}

/// The order of the orchestrator's steps: push, pull request, summary.
fn do_rank(d: Option<Do>) -> u8 {
    match d {
        Some(Do::Push) => 0,
        Some(Do::PullRequest) => 1,
        _ => 2,
    }
}

fn rank(role: Role) -> u8 {
    match role {
        Role::Planner => 0,
        Role::Implementer => 1,
        Role::Reviewer => 2,
        Role::Orchestrator => 3,
    }
}

mod check;

#[cfg(test)]
mod tests;
