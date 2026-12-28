//! What a comparison is expected to cost, before it starts (workflows.md section 22.11). Computed from two things only: the tokens the
//! recorded runs of the same worker used (the scorecard's rows) and the price of the model as the owner set it. Where either is missing the
//! answer is "unknown" with the reason, never a number made up. The estimate is a mean of past runs, not a promise: the page says how many runs
//! it comes from, and that cached tokens are counted at the full price.

use serde::Serialize;

use super::{WorkerSpec, MAX_CANDIDATES, MIN_CANDIDATES};
use crate::workflow::engine::{Engine, EngineError};
use crate::workflow::definition::{Definition, Kind, Role, WorkerRef};
use crate::workflow::scorecard::{name, worker_word, Row};
use crate::workflow::scorecard::MIN_SAMPLES;

/// What the daemon says of a model's price.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Billing {
    /// Micro-units of `currency` per million input and output tokens.
    Priced { input: i64, output: i64, currency: String },
    /// A model on this machine: nothing is paid.
    Free,
    /// No price (or the model is not known): the sentence that says why.
    Unknown(String),
}

/// One amount: known, or unknown with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Amount {
    Known { micro: i64, currency: String },
    /// A model on this machine: no money.
    Free,
    Unknown { reason: String },
}

impl Amount {
    fn unknown(reason: impl Into<String>) -> Self {
        Self::Unknown { reason: reason.into() }
    }
}

/// The mean tokens of the recorded runs of one role of one worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub role: String,
    /// The model the price was asked for (empty when none could be named).
    pub model: String,
    /// How many recorded runs the mean comes from.
    pub runs: u32,
    /// Fewer runs than the scorecard calls enough to compare.
    pub few: bool,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateEstimate {
    pub worker: WorkerSpec,
    pub parts: Vec<Part>,
    pub total: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub workflow: String,
    pub candidates: Vec<CandidateEstimate>,
    /// All candidates together; unknown when any part of any is.
    pub total: Amount,
    /// What the numbers are, in words, for the page.
    pub basis: String,
}

pub const BASIS: &str = "The mean tokens of recorded runs of the same worker and model, at the price you set; cached tokens are counted at the full price, so the real cost can be lower. Not a promise or a limit.";

/// The mean of `rows` (role, worker, model) as `(runs, input, output)`; rows that did not record their tokens, or a backfilled row that cannot
/// know them, are not used. Only a row of exactly the model priced now counts: a row with no model (the profile's own, whatever it was then)
/// or of another model says nothing about this price. `None` tokens with runs over 0 mean the mean does not fit a number.
fn mean(rows: &[Row], role: Role, worker: &WorkerRef, model: &str) -> (u32, Option<u64>, Option<u64>) {
    let (word, model) = (worker_word(worker), name(model));
    let used: Vec<(u64, u64)> = rows
        .iter()
        .filter(|r| !model.is_empty() && r.role == role.word() && r.worker == word && r.model == model && r.knows("inputTokens") && r.knows("outputTokens"))
        .filter_map(|r| Some((r.input_tokens?, r.output_tokens?)))
        .collect();
    let n = used.len() as u64;
    if n == 0 {
        return (0, None, None);
    }
    let (i, o) = used.iter().fold((0u128, 0u128), |(i, o), (a, b)| (i + u128::from(*a), o + u128::from(*b)));
    let up = |sum: u128| u64::try_from(sum.div_ceil(u128::from(n))).ok();
    (u32::try_from(n).unwrap_or(u32::MAX), up(i), up(o))
}

fn micro(price: (i64, i64), tokens: (u64, u64)) -> Option<i64> {
    let side = |t: u64, p: i64| i128::from(t).checked_mul(i128::from(p));
    let sum = side(tokens.0, price.0)?.checked_add(side(tokens.1, price.1)?)?;
    i64::try_from(sum.checked_add(999_999)? / 1_000_000).ok()
}

/// One part: a role of a worker with the model it would use. `model` is the ref, or why none can be named.
fn part(rows: &[Row], role: Role, worker: &WorkerRef, model: Result<String, String>, billing: &dyn Fn(&str) -> Billing) -> Part {
    let role_word = role.word().to_string();
    let (shown, model) = match model {
        Ok(m) => (m.clone(), Ok(m)),
        Err(why) => (String::new(), Err(why)),
    };
    let (runs, input, output) = mean(rows, role, worker, shown.as_str());
    let cost = match (&model, input, output) {
        (Err(why), _, _) => Amount::unknown(why.clone()),
        (Ok(_), Some(i), Some(o)) => match billing(&shown) {
            Billing::Free => Amount::Free,
            Billing::Unknown(why) => Amount::Unknown { reason: why },
            Billing::Priced { input: pi, output: po, currency } => match micro((pi, po), (i, o)) {
                Some(micro) => Amount::Known { micro, currency },
                None => Amount::unknown("the amount is too large to count"),
            },
        },
        (Ok(_), _, _) if runs > 0 => Amount::unknown("the recorded tokens are too many to count"),
        (Ok(_), _, _) => Amount::unknown(format!("no recorded run of {} as {} used this model yet", worker_word(worker), role_word)),
    };
    Part { role: role_word, model: shown, runs, few: runs < MIN_SAMPLES, input_tokens: input, output_tokens: output, cost }
}

/// The sum of amounts: known only when every one is known (or free) and they share one currency.
pub fn sum(amounts: &[&Amount]) -> Amount {
    let (mut total, mut currency, mut any_money) = (0i64, String::new(), false);
    for a in amounts {
        match a {
            Amount::Unknown { reason } => return Amount::unknown(reason.clone()),
            Amount::Free => {}
            Amount::Known { micro, currency: c } => {
                if any_money && *c != currency {
                    return Amount::unknown(format!("the prices are in {currency} and {c}: no currency is converted"));
                }
                currency = c.clone();
                any_money = true;
                let Some(next) = total.checked_add(*micro) else { return Amount::unknown("the amount is too large to count") };
                total = next;
            }
        }
    }
    if any_money { Amount::Known { micro: total, currency } } else { Amount::Free }
}

/// The estimate of `workers` trying one task of `def`: each candidate's implementer and the reviewer, from `rows`. `model_of` names the
/// model ref of a subagent worker (its own, or its profile's) or says why it cannot; a coder has no price KAgent can see.
pub fn estimate(def: &Definition, workers: &[WorkerSpec], rows: &[Row], model_of: &dyn Fn(&WorkerSpec) -> Result<String, String>, billing: &dyn Fn(&str) -> Billing) -> Estimate {
    let reviewer = def.step(Role::Reviewer);
    let candidates: Vec<CandidateEstimate> = workers
        .iter()
        .map(|w| {
            let wr = WorkerRef { kind: w.kind, profile: w.profile.clone() };
            let model = match w.kind {
                Kind::Coder => Err("a coding agent is billed by its own subscription or provider, outside KAgent: no price is known".to_string()),
                Kind::Subagent => model_of(w),
            };
            let mut parts = vec![part(rows, Role::Implementer, &wr, model, billing)];
            if let Some(step) = reviewer {
                parts.push(match step.worker.as_ref() {
                    // A step that names no worker is a part of unknown cost, never left out of the total.
                    None => Part { role: Role::Reviewer.word().to_string(), model: String::new(), runs: 0, few: true, input_tokens: None, output_tokens: None, cost: Amount::unknown("the reviewer step names no worker: its cost is not known") },
                    Some(rw) => {
                        let rmodel = match rw.kind {
                            Kind::Coder => Err("the reviewer is a coding agent, billed outside KAgent: no price is known".to_string()),
                            Kind::Subagent => match step.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                                Some(m) => Ok(m.to_string()),
                                None => model_of(&WorkerSpec { kind: rw.kind, profile: rw.profile.clone(), model: None }),
                            },
                        };
                        part(rows, Role::Reviewer, rw, rmodel, billing)
                    }
                });
            }
            let total = sum(&parts.iter().map(|p| &p.cost).collect::<Vec<_>>());
            CandidateEstimate { worker: w.clone(), parts, total }
        })
        .collect();
    let total = sum(&candidates.iter().map(|c| &c.total).collect::<Vec<_>>());
    Estimate { workflow: def.name.clone(), candidates, total, basis: BASIS.into() }
}

impl Engine {
    /// The estimate for a comparison the owner is composing: the workflow's definition and the same checks `start_comparison` makes of
    /// the shape (a workflow without a planner, 2 to 4 workers). Nothing is made or recorded.
    pub fn estimate_comparison(&self, workflow: &str, workers: &[WorkerSpec], billing: &dyn Fn(&str) -> Billing) -> Result<Estimate, EngineError> {
        let def = (self.definitions)(workflow).map_err(|e| EngineError::Invalid(format!("workflow '{workflow}': {e}")))?;
        if def.step(Role::Planner).is_some() || def.step(Role::Implementer).is_none() {
            return Err(EngineError::Invalid("a comparison tries one task: pick a workflow with an implementer and no planner step (implement-review)".into()));
        }
        if !(MIN_CANDIDATES..=MAX_CANDIDATES).contains(&workers.len()) {
            return Err(EngineError::Invalid(format!("workers: {MIN_CANDIDATES} to {MAX_CANDIDATES}, not {}", workers.len())));
        }
        // The replays of backtests are trials, not the record of a worker's runs.
        let mut rows = self.scorecard().map(|s| s.snapshot().0).unwrap_or_default();
        rows.retain(|r| !r.backtest);
        let model_of = |w: &WorkerSpec| -> Result<String, String> {
            if let Some(m) = w.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                return Ok(m.to_string());
            }
            match (self.profiles)(&w.profile) {
                None => Err(format!("no profile '{}'", w.profile)),
                Some(p) if p.model.trim().is_empty() => Err(format!("{} follows the chat model, which can change: name a model to get a cost", w.profile)),
                Some(p) => Ok(p.model.trim().to_string()),
            }
        };
        Ok(estimate(&def, workers, &rows, &model_of, billing))
    }
}

#[cfg(test)]
mod tests;
