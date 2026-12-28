//! The groups of the scorecard (workflows.md sections 18.2 and 18.3): the rows summed by (role, worker, model, class). Sums and counts only:
//! no average, no rate, no rank. The page divides, and says how many rows each number comes from.

use serde::Serialize;

use super::row::Row;
use crate::workflow::class::TaskClass;

/// Fewer rows than this and a group is "too few to compare" (18.3).
pub const MIN_SAMPLES: u32 = 5;

/// What the page asks for.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// A definition's name.
    pub workflow: Option<String>,
    /// Rows whose task ended within this many days of `now`.
    pub days: Option<u32>,
    /// The class is part of the key.
    pub by_class: bool,
    /// Rows of the candidates of comparisons: all, only those, or none of them (workflows.md section 22.8).
    pub comparison: Mix,
    /// Rows of the replays of backtests too (workflows.md section 32.6); off: they are left out.
    pub backtests: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mix {
    #[default]
    All,
    Only,
    Exclude,
}

impl Mix {
    /// `only`, `exclude`; anything else (or nothing) is all.
    pub fn parse(word: Option<&str>) -> Self {
        match word.map(str::trim) {
            Some("only") => Self::Only,
            Some("exclude") => Self::Exclude,
            _ => Self::All,
        }
    }

    fn passes(self, comparison: bool) -> bool {
        match self {
            Self::All => true,
            Self::Only => comparison,
            Self::Exclude => !comparison,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub role: String,
    pub worker: String,
    pub model: String,
    /// `None`: both classes together (or the planner).
    pub class: Option<TaskClass>,
    pub tasks: u32,
    pub too_few: bool,
    pub done: u32,
    pub accepted: u32,
    pub failed: u32,
    pub dropped: u32,
    pub stopped: u32,
    pub first_pass: u32,
    pub rounds: u32,
    pub changes_received: u32,
    pub passes_given: u32,
    pub checks_run: u32,
    pub checks_failed: u32,
    pub attempts: u32,
    pub retries: u32,
    pub auto_retries: u32,
    pub continued_other_model: u32,
    pub limit_parks: u32,
    pub budget_parks: u32,
    pub stalls: u32,
    pub requests: Option<u64>,
    pub requests_rows: u32,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub tokens_rows: u32,
    pub seconds: u64,
    pub planned: u32,
    pub planned_done: u32,
    /// Rows made later from runs that ended before scorecards existed; the numbers a row cannot know are left out of the sums above.
    pub backfilled: u32,
}

fn add(a: &mut Option<u64>, b: Option<u64>) {
    if let Some(b) = b {
        *a = Some(a.unwrap_or(0).saturating_add(b));
    }
}

fn new(row: &Row, by_class: bool) -> Group {
    Group {
        role: row.role.clone(),
        worker: row.worker.clone(),
        model: row.model.clone(),
        class: row.class.filter(|_| by_class),
        tasks: 0,
        too_few: true,
        done: 0,
        accepted: 0,
        failed: 0,
        dropped: 0,
        stopped: 0,
        first_pass: 0,
        rounds: 0,
        changes_received: 0,
        passes_given: 0,
        checks_run: 0,
        checks_failed: 0,
        attempts: 0,
        retries: 0,
        auto_retries: 0,
        continued_other_model: 0,
        limit_parks: 0,
        budget_parks: 0,
        stalls: 0,
        requests: None,
        requests_rows: 0,
        input_tokens: None,
        output_tokens: None,
        tokens_rows: 0,
        seconds: 0,
        planned: 0,
        planned_done: 0,
        backfilled: 0,
    }
}

/// `n` when the row knows the field, else nothing: unknown is never added as zero.
fn known(row: &Row, field: &str, n: u32) -> u32 {
    if row.knows(field) { n } else { 0 }
}

fn order(role: &str) -> u8 {
    match role {
        "planner" => 0,
        "implementer" => 1,
        _ => 2,
    }
}

/// The groups of the rows that pass `filter`, at `now` (unix seconds), planner first, then implementer, then reviewer; inside a role the larger
/// sample first.
pub fn groups(rows: &[Row], filter: &Filter, now: i64) -> Vec<Group> {
    let since = filter.days.map(|d| now - i64::from(d) * 86_400);
    let mut out: Vec<Group> = Vec::new();
    for row in rows.iter().filter(|r| filter.workflow.as_deref().is_none_or(|w| r.workflow == w) && since.is_none_or(|s| r.at >= s) && filter.comparison.passes(r.comparison) && (filter.backtests || !r.backtest)) {
        let class = row.class.filter(|_| filter.by_class);
        let i = match out.iter().position(|g| g.role == row.role && g.worker == row.worker && g.model == row.model && g.class == class) {
            Some(i) => i,
            None => {
                out.push(new(row, filter.by_class));
                out.len() - 1
            }
        };
        let g = &mut out[i];
        g.tasks += 1;
        match row.outcome.as_str() {
            "done" => g.done += 1,
            "accepted" => g.accepted += 1,
            "failed" => g.failed += 1,
            "dropped" => g.dropped += 1,
            "stopped" => g.stopped += 1,
            _ => {}
        }
        g.first_pass += known(row, "firstPass", u32::from(row.first_pass));
        g.rounds += row.rounds;
        g.changes_received += known(row, "changesReceived", row.changes_received);
        g.passes_given += row.passes_given;
        g.checks_run += row.checks_run;
        g.checks_failed += row.checks_failed;
        g.attempts += known(row, "attempts", row.attempts);
        g.retries += known(row, "retries", row.retries);
        g.auto_retries += known(row, "autoRetries", row.auto_retries);
        g.continued_other_model += known(row, "continuedOtherModel", u32::from(row.continued_other_model));
        g.limit_parks += known(row, "limitParks", row.limit_parks);
        g.budget_parks += known(row, "budgetParks", row.budget_parks);
        g.stalls += known(row, "stalls", row.stalls);
        g.backfilled += u32::from(row.backfilled);
        add(&mut g.requests, row.requests);
        g.requests_rows += u32::from(row.requests.is_some());
        add(&mut g.input_tokens, row.input_tokens);
        add(&mut g.output_tokens, row.output_tokens);
        g.tokens_rows += u32::from(row.input_tokens.is_some() || row.output_tokens.is_some());
        g.seconds = g.seconds.saturating_add(row.seconds);
        g.planned += row.planned;
        g.planned_done += row.planned_done;
    }
    for g in &mut out {
        g.too_few = g.tasks < MIN_SAMPLES;
    }
    out.sort_by(|a, b| order(&a.role).cmp(&order(&b.role)).then(b.tasks.cmp(&a.tasks)).then(a.worker.cmp(&b.worker)).then(a.model.cmp(&b.model)).then(a.class.map(TaskClass::word).cmp(&b.class.map(TaskClass::word))));
    out
}

/// The workflow names in the rows, sorted: what the page's filter offers.
pub fn workflows(rows: &[Row]) -> Vec<String> {
    let mut v: Vec<String> = rows.iter().map(|r| r.workflow.clone()).collect();
    v.sort();
    v.dedup();
    v
}

/// The groups as a short text table, for `workflow_status` (read only). Numbers only, each with its sample.
pub fn table(groups: &[Group]) -> String {
    if groups.is_empty() {
        return "The scorecard has no rows yet: it counts runs that ended after it was added.\n".into();
    }
    let mut out = format!("Scorecard (facts counted from finished runs; groups under {MIN_SAMPLES} are too few to compare):\n");
    for g in groups {
        let class = g.class.map_or(String::new(), |c| format!(", {}", c.word()));
        let model = if g.model.is_empty() { "profile's model" } else { g.model.as_str() };
        let unit = if g.role == "planner" { "plans" } else { "tasks" };
        let mut line = format!("- {} {} ({model}{class}): {} {unit}", g.role, g.worker, g.tasks);
        if g.too_few {
            line.push_str(", too few to compare");
        }
        match g.role.as_str() {
            "implementer" => line.push_str(&format!("; done {}, accepted {}, failed {}; first-round passes {}; rounds {}; reviewer changes {}; checks failed {} of {}; retries {}; parks {}/{}/{} (limit/budget/stall)", g.done, g.accepted, g.failed, g.first_pass, g.rounds, g.changes_received, g.checks_failed, g.checks_run, g.retries, g.limit_parks, g.budget_parks, g.stalls)),
            "reviewer" => line.push_str(&format!("; verdicts {}: pass {}, changes {}", g.rounds, g.passes_given, g.changes_received)),
            _ => line.push_str(&format!("; plans written {}, rejected by the owner {}; tasks planned {}, done {}", g.rounds, g.changes_received, g.planned, g.planned_done)),
        }
        if g.backfilled > 0 {
            line.push_str(&format!("; {} of {} rows were made later from older runs (parks, stalls and what the run did not record are not counted for them)", g.backfilled, g.tasks));
        }
        let n = |v: Option<u64>| v.map_or("not reported".to_string(), |v| v.to_string());
        line.push_str(&format!("; requests {} over {} of {}; tokens in {} out {} over {}; {}s\n", n(g.requests), g.requests_rows, g.tasks, n(g.input_tokens), n(g.output_tokens), g.tokens_rows, g.seconds));
        out.push_str(&line);
    }
    out
}
