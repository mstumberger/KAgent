//! One row of the scorecard (workflows.md section 18.1): a task and a role, from what the engine recorded. Facts only: every field is a count,
//! a sum or a word of the engine's own enums or of the owner's configuration. No text of a worker, a model or a tool is ever copied.

use serde::{Deserialize, Serialize};

use super::super::checks::CheckOutcome;
use super::super::class::TaskClass;
use super::super::definition::{Role, WorkerRef};
use super::super::model::{Run, RunState, Task, TaskState, Verdict};
use super::super::usage::Totals;
use crate::agent::children::cut;

/// Times a task parked, by the role that was working (workflows.md section 18.4). Never reset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ParkCount {
    pub limit: u32,
    pub budget: u32,
    pub stall: u32,
}

/// The most characters of a name kept in a row.
const NAME_MAX: usize = 120;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub v: u32,
    pub run: String,
    /// The task's id; empty for the planner.
    pub task: String,
    /// `planner`, `implementer` or `reviewer`.
    pub role: String,
    pub workflow: String,
    /// `kind:profile` of the step that ran.
    pub worker: String,
    /// The model ref the engine used; empty = the profile's own.
    pub model: String,
    /// `None` for the planner.
    pub class: Option<TaskClass>,
    /// Unix seconds when the task ended (the run's last change for a planner).
    pub at: i64,
    /// `done`, `accepted`, `failed`, `dropped` or `stopped`.
    pub outcome: String,
    pub rounds: u32,
    pub first_pass: bool,
    pub changes_received: u32,
    pub passes_given: u32,
    pub checks_run: u32,
    pub checks_failed: u32,
    pub attempts: u32,
    pub retries: u32,
    pub auto_retries: u32,
    pub continued_other_model: bool,
    pub limit_parks: u32,
    pub budget_parks: u32,
    pub stalls: u32,
    pub requests: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub seconds: u64,
    pub planned: u32,
    pub planned_done: u32,
    /// The task was a candidate of a comparison (workflows.md section 22.8): the same task, the same base, the same checks. A flag and no
    /// label, no comparison id: a row never says which candidate it was.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub comparison: bool,
    /// The run was a replay of a backtest (workflows.md section 32.6): real work of the model, left out of the page unless asked for.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub backtest: bool,
    /// The row was made later from a stored run that ended before scorecards existed (workflows.md section 18.8), not when the run ended.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub backfilled: bool,
    /// The fields (their JSON names) a backfilled row cannot know: the number in them is a placeholder and no group sums it. Empty when
    /// every field is known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            v: 1,
            run: String::new(),
            task: String::new(),
            role: String::new(),
            workflow: String::new(),
            worker: String::new(),
            model: String::new(),
            class: None,
            at: 0,
            outcome: String::new(),
            rounds: 0,
            first_pass: false,
            changes_received: 0,
            passes_given: 0,
            checks_run: 0,
            checks_failed: 0,
            attempts: 0,
            retries: 0,
            auto_retries: 0,
            continued_other_model: false,
            limit_parks: 0,
            budget_parks: 0,
            stalls: 0,
            requests: None,
            input_tokens: None,
            output_tokens: None,
            seconds: 0,
            planned: 0,
            planned_done: 0,
            comparison: false,
            backtest: false,
            backfilled: false,
            unknown: Vec::new(),
        }
    }
}

impl Row {
    /// The identity of a row: a later row with the same key replaces it (a run that was reopened and ended again).
    pub fn key(&self) -> (&str, &str, &str) {
        (&self.run, &self.task, &self.role)
    }

    /// The field (a JSON name such as `limitParks`) is known: it was counted when the run ended, or the row says what it knows.
    pub fn knows(&self, field: &str) -> bool {
        !self.unknown.iter().any(|u| u == field)
    }
}

/// `kind:profile`.
pub fn worker_word(w: &WorkerRef) -> String {
    format!("{}:{}", serde_json::to_value(w.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(), w.profile)
}

/// A reviewer took part in `round` of the task (its worker record carries the round).
fn reviewed(t: &Task, round: u32) -> bool {
    t.workers.iter().any(|w| w.role == Role::Reviewer.word() && w.round == round)
}

fn outcome(t: &Task) -> Option<&'static str> {
    match t.state {
        TaskState::Done if t.accepted => Some("accepted"),
        TaskState::Done => Some("done"),
        TaskState::Failed => Some("failed"),
        TaskState::Dropped => Some("dropped"),
        TaskState::Stopped => Some("stopped"),
        _ => None,
    }
}

/// What the workers of `role` used in the task (H1).
fn usage_of(t: &Task, role: Role) -> Totals {
    let mut sum = Totals::default();
    for w in t.workers.iter().filter(|w| w.role == role.word()) {
        sum.merge(&w.usage);
    }
    sum
}

pub(crate) fn name(text: &str) -> String {
    cut(&text.chars().filter(|c| !c.is_control()).collect::<String>(), NAME_MAX).to_string()
}

/// The rows of a run that ended: one per task and role that took part, and the planner's. Empty for a run that is not final.
pub fn rows_of(run: &Run) -> Vec<Row> {
    build(run, false)
}

/// The rows of a stored run that ended before scorecards existed (section 18.8): the same facts, from what the run holds. What an old run did not
/// record (parks and stalls always, attempts when the task has none, the reviewers' verdicts when it has no worker records) is named in `unknown`.
pub fn backfill_rows_of(run: &Run) -> Vec<Row> {
    build(run, true)
}

const PARKS: [&str; 3] = ["limitParks", "budgetParks", "stalls"];
const ATTEMPTS: [&str; 4] = ["attempts", "retries", "autoRetries", "continuedOtherModel"];
const VERDICTS: [&str; 2] = ["firstPass", "changesReceived"];

fn unknown_of(t: &Task, role: Role) -> Vec<String> {
    let mut v: Vec<&str> = PARKS.to_vec();
    if t.attempts.is_empty() {
        v.extend(ATTEMPTS);
    }
    if role == Role::Implementer && t.workers.is_empty() {
        v.extend(VERDICTS);
    }
    v.into_iter().map(String::from).collect()
}

fn build(run: &Run, backfill: bool) -> Vec<Row> {
    // A flow's steps are no roles of a pipeline: nothing about them is compared (flows.md section 2.7).
    if !run.state.is_final() || run.flow.is_some() {
        return Vec::new();
    }
    let at_run = run.updated_at.timestamp();
    let base = |role: Role| Row { run: run.id.clone(), role: role.word().into(), workflow: name(&run.workflow), at: at_run, comparison: run.compare.is_some(), backtest: run.backtest.is_some(), backfilled: backfill, ..Row::default() };
    let mut rows = Vec::new();
    // A replay has the recorded plan: no planner ran, so there is no planner to count.
    if let Some(step) = run.definition.step(Role::Planner).filter(|_| run.backtest.is_none() && (run.planner_session.is_some() || !run.tasks.is_empty())) {
        let Some(w) = step.worker.as_ref() else { return rows };
        let done = run.tasks.iter().filter(|t| t.state == TaskState::Done).count() as u32;
        let state = match (run.tasks.is_empty(), run.state) {
            (false, _) => "done",
            (true, RunState::Stopped) => "stopped",
            (true, _) => "failed",
        };
        rows.push(Row {
            worker: worker_word(w),
            model: name(step.model.as_deref().unwrap_or("")),
            outcome: state.into(),
            rounds: 1 + run.rejections,
            changes_received: run.rejections,
            requests: run.planner_usage.requests,
            input_tokens: run.planner_usage.input_tokens,
            output_tokens: run.planner_usage.output_tokens,
            seconds: run.planner_usage.seconds,
            planned: run.tasks.len() as u32,
            planned_done: done,
            ..base(Role::Planner)
        });
    }
    for t in &run.tasks {
        let Some(end) = outcome(t) else { continue };
        // A task of today's run has an attempt; an old one took part when a worker or a round is recorded.
        if t.attempts.is_empty() && !(backfill && (!t.workers.is_empty() || !t.rounds.is_empty())) {
            continue;
        }
        let at = t.ended_at.map_or(at_run, |e| e.timestamp());
        let parks = |role: Role| t.parked.get(role.word()).copied().unwrap_or_default();
        if let Some((w, model)) = run.definition.worker_for(t) {
            let p = parks(Role::Implementer);
            let u = usage_of(t, Role::Implementer);
            let picked = t.models.get(Role::Implementer.word());
            rows.push(Row {
                task: t.id.clone(),
                class: Some(t.class),
                at,
                worker: worker_word(w),
                model: name(picked.map(String::as_str).or(model).unwrap_or("")),
                outcome: end.into(),
                rounds: t.rounds.len() as u32,
                first_pass: end == "done" && t.rounds.first().is_some_and(|r| r.verdict == Some(Verdict::Pass) && reviewed(t, r.round)),
                changes_received: t.rounds.iter().filter(|r| r.verdict == Some(Verdict::Changes) && reviewed(t, r.round)).count() as u32,
                checks_run: t.rounds.iter().map(|r| r.checks.len() as u32).sum(),
                checks_failed: t.rounds.iter().flat_map(|r| r.checks.iter()).filter(|c| c.blocks() && c.outcome != CheckOutcome::Passed).count() as u32,
                attempts: t.attempts.len() as u32,
                retries: t.attempts.len().saturating_sub(1) as u32,
                auto_retries: t.attempts.iter().filter(|a| a.auto).count() as u32,
                continued_other_model: picked.is_some(),
                limit_parks: p.limit,
                budget_parks: p.budget,
                stalls: p.stall,
                requests: u.requests,
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
                seconds: u.seconds,
                unknown: if backfill { unknown_of(t, Role::Implementer) } else { Vec::new() },
                ..base(Role::Implementer)
            });
        }
        if let Some(step) = run.definition.step(Role::Reviewer).filter(|_| t.workers.iter().any(|w| w.role == Role::Reviewer.word())) {
            let Some(w) = step.worker.as_ref() else { continue };
            let p = parks(Role::Reviewer);
            let u = usage_of(t, Role::Reviewer);
            let picked = t.models.get(Role::Reviewer.word());
            let given: Vec<Verdict> = t.rounds.iter().filter(|r| reviewed(t, r.round)).filter_map(|r| r.verdict).collect();
            rows.push(Row {
                task: t.id.clone(),
                class: Some(t.class),
                at,
                worker: worker_word(w),
                model: name(picked.map(String::as_str).or(step.model.as_deref()).unwrap_or("")),
                outcome: end.into(),
                rounds: given.len() as u32,
                changes_received: given.iter().filter(|v| **v == Verdict::Changes).count() as u32,
                passes_given: given.iter().filter(|v| **v == Verdict::Pass).count() as u32,
                continued_other_model: picked.is_some(),
                limit_parks: p.limit,
                budget_parks: p.budget,
                stalls: p.stall,
                requests: u.requests,
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
                seconds: u.seconds,
                unknown: if backfill { unknown_of(t, Role::Reviewer) } else { Vec::new() },
                ..base(Role::Reviewer)
            });
        }
    }
    rows
}
