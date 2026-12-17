//! A budget and a stall limit per run and task (workflows.md section 17): the types of a definition's `budget`, the limit that applies to
//! a request, the check that decides whether a request may be sent, and the hold a parked task carries. Pure: the engine's side (what is in
//! flight, which workers run now) is `gate.rs`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::definition::{Definition, Role};
use super::model::Run;
use super::usage::Totals;

pub const MAX_REQUESTS: u64 = 1_000_000;
pub const MAX_TOKENS: u64 = 1_000_000_000_000;
pub const MAX_MINUTES: u64 = 100_000;
pub const MAX_STALL_MINUTES: u64 = 1_440;
pub const MAX_STALL_REQUESTS: u64 = 1_000;
pub const MAX_REPEATS: u64 = 100;
/// Overshoot notes kept per run.
pub const MAX_OVER: usize = 50;

/// At most so many requests, tokens and minutes. Each unit is optional: none set is no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, default)]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
}

/// The stall limit of a definition (section 17.7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, default)]
pub struct Stall {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeats: Option<u64>,
}

/// The `budget` of a definition (section 17.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, default)]
pub struct Budget {
    #[serde(skip_serializing_if = "Limits::is_none")]
    pub run: Limits,
    /// The default of every task.
    #[serde(skip_serializing_if = "Limits::is_none")]
    pub task: Limits,
    #[serde(skip_serializing_if = "Stall::is_none")]
    pub stall: Stall,
}

impl Stall {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }
}

impl Budget {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The ranges of section 17.2, each message naming the field.
    pub fn check(&self) -> Result<(), String> {
        self.run.check("budget.run")?;
        self.task.check("budget.task")?;
        range("budget.stall.minutes", self.stall.minutes, MAX_STALL_MINUTES, 1)?;
        range("budget.stall.requests", self.stall.requests, MAX_STALL_REQUESTS, 1)?;
        range("budget.stall.repeats", self.stall.repeats, MAX_REPEATS, 2)
    }
}

fn range(field: &str, n: Option<u64>, max: u64, min: u64) -> Result<(), String> {
    match n {
        Some(n) if !(min..=max).contains(&n) => Err(format!("{field}: {min} to {max}, not {n}")),
        _ => Ok(()),
    }
}

impl Limits {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    pub fn check(&self, at: &str) -> Result<(), String> {
        range(&format!("{at}.requests"), self.requests, MAX_REQUESTS, 1)?;
        range(&format!("{at}.tokens"), self.tokens, MAX_TOKENS, 1)?;
        range(&format!("{at}.minutes"), self.minutes, MAX_MINUTES, 1)
    }

    /// Unit by unit: this one's number, else `other`'s.
    pub fn or(self, other: Limits) -> Limits {
        Limits { requests: self.requests.or(other.requests), tokens: self.tokens.or(other.tokens), minutes: self.minutes.or(other.minutes) }
    }

    pub fn get(&self, unit: Unit) -> Option<u64> {
        match unit {
            Unit::Requests => self.requests,
            Unit::Tokens => self.tokens,
            Unit::Minutes => self.minutes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Requests,
    Tokens,
    Minutes,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Requests, Unit::Tokens, Unit::Minutes];

    pub fn word(self) -> &'static str {
        match self {
            Self::Requests => "requests",
            Self::Tokens => "tokens",
            Self::Minutes => "minutes",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Task,
    Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldKind {
    Budget,
    Stall,
}

/// Why a parked task waits for the owner (section 17.5): a budget reached, or a stall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub kind: HoldKind,
    pub scope: Scope,
    /// `requests`, `tokens`, `minutes` or (a stall) `repeats`.
    pub unit: String,
    /// In the unit (minutes: whole minutes, rounded down).
    pub used: u64,
    pub limit: u64,
    /// How far past the limit what was streamed or answered went (0 for a request that was refused before it was sent).
    #[serde(default)]
    pub over: u64,
}

impl Hold {
    /// The reason a parked task shows.
    pub fn reason(&self) -> String {
        match self.kind {
            HoldKind::Budget => {
                let of = if self.scope == Scope::Run { " of the whole run" } else { "" };
                let over = if self.over > 0 { format!(" ({} over the limit)", self.over) } else { String::new() };
                format!("budget: {}{of}, used {} of {}{over}", self.unit, self.used, self.limit)
            }
            HoldKind::Stall => match self.unit.as_str() {
                "minutes" => format!("stalled: no progress for {} minutes", self.limit),
                "requests" => format!("stalled: no progress for {} requests", self.limit),
                _ => format!("stalled: the same call {} times in a row", self.limit),
            },
        }
    }

    /// What a task that was dropped or stopped there says in the report.
    pub fn stopped_line(&self) -> String {
        match self.kind {
            HoldKind::Budget => format!("stopped at its budget: {} of {} {}", self.used, self.limit, self.unit),
            HoldKind::Stall => format!("stopped after it {}", self.reason()),
        }
    }
}

/// What the owner raised (section 17.6): absolute new limits, stored on the run, never in the definition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Raised {
    #[serde(skip_serializing_if = "Limits::is_none")]
    pub run: Limits,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, Limits>,
}

impl Raised {
    pub fn is_empty(&self) -> bool {
        self.run.is_none() && self.tasks.is_empty()
    }
}

/// A limit that an answer or a stream went past (section 17.3: the overshoot is recorded, never hidden).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Over {
    /// Empty for the run's.
    pub task: String,
    pub scope: Scope,
    pub unit: Unit,
    pub used: u64,
    pub limit: u64,
}

/// What a holder used, in the units of the limits. Seconds include the workers that run now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    pub requests: u64,
    pub tokens: u64,
    pub seconds: u64,
}

impl Used {
    /// From H1's totals (`None` = not reported = 0 here), plus the seconds of the workers running now.
    pub fn of(t: &Totals, live_seconds: u64) -> Self {
        Self { requests: t.requests.unwrap_or(0), tokens: t.input_tokens.unwrap_or(0).saturating_add(t.output_tokens.unwrap_or(0)), seconds: t.seconds.saturating_add(live_seconds) }
    }

    /// The number in the unit (minutes rounded down).
    pub fn in_unit(&self, unit: Unit) -> u64 {
        match unit {
            Unit::Requests => self.requests,
            Unit::Tokens => self.tokens,
            Unit::Minutes => self.seconds / 60,
        }
    }

    /// Has it reached `limit` of `unit`? `flying`: requests sent and not answered yet.
    pub fn reached(&self, unit: Unit, limit: u64, flying: u64) -> bool {
        match unit {
            Unit::Requests => self.requests.saturating_add(flying) >= limit,
            Unit::Tokens => self.tokens >= limit,
            Unit::Minutes => self.seconds >= limit.saturating_mul(60),
        }
    }

    /// Is it beyond `limit` (an answer passed it)?
    pub fn past(&self, unit: Unit, limit: u64) -> bool {
        match unit {
            Unit::Requests => self.requests > limit,
            Unit::Tokens => self.tokens > limit,
            Unit::Minutes => self.seconds > limit.saturating_mul(60),
        }
    }
}

/// The first unit of `limits` that `used` has reached: requests, tokens, minutes.
pub fn first_reached(limits: &Limits, used: &Used, flying: u64) -> Option<(Unit, u64, u64)> {
    Unit::ALL.into_iter().find_map(|u| {
        let limit = limits.get(u)?;
        used.reached(u, limit, flying).then(|| (u, used.in_unit(u).saturating_add(if u == Unit::Requests { flying } else { 0 }), limit))
    })
}

/// The limits of the run: the owner's raise, else the definition's.
pub fn run_limits(run: &Run) -> Limits {
    run.raised.run.or(run.definition.budget.run)
}

/// The limits for a request of a worker of `role` in `task` (empty: the planner): the owner's raise for the task, else the step's own,
/// else the definition's default. The planner has its step's only.
pub fn task_limits(run: &Run, task: &str, role: Role) -> Limits {
    let step = run.definition.step(role).map(|s| s.budget).unwrap_or_default();
    if task.is_empty() {
        return step;
    }
    run.raised.tasks.get(task).copied().unwrap_or_default().or(step).or(run.definition.budget.task)
}

/// What a holder has used now: the task's totals (the planner's own for no task) and the run's.
pub fn used_of(run: &Run, task: &str, live_task: u64, live_run: u64) -> (Used, Used) {
    let mine = if task.is_empty() { Used::of(&run.planner_usage, live_task) } else { Used::of(&run.task(task).map(|t| t.usage.clone()).unwrap_or_default(), live_task) };
    (mine, Used::of(&run.usage, live_run))
}

/// "requests 12 of 40, tokens not limited, minutes 3 of 30": what the engine enforces beside what is used.
pub fn describe(limits: &Limits, used: &Used) -> String {
    Unit::ALL
        .iter()
        .map(|u| match limits.get(*u) {
            Some(l) => format!("{} {} of {l}", u.word(), used.in_unit(*u)),
            None => format!("{} not limited", u.word()),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A refused request: who ran out of what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub scope: Scope,
    pub unit: Unit,
    pub used: u64,
    pub limit: u64,
}

impl Reached {
    pub fn hold(&self) -> Hold {
        Hold { kind: HoldKind::Budget, scope: self.scope, unit: self.unit.word().into(), used: self.used, limit: self.limit, over: self.used.saturating_sub(self.limit) }
    }
}

/// Seconds of workers running now, and requests in flight: of the task and of the run.
#[derive(Debug, Clone, Copy, Default)]
pub struct Moment {
    pub live_task: u64,
    pub live_run: u64,
    pub flying_task: u64,
    pub flying_run: u64,
}

/// May a worker of `role` in `task` send a request? The run's units come first, then the task's.
pub fn check(run: &Run, task: &str, role: Role, m: &Moment) -> Option<Reached> {
    let (mine, all) = used_of(run, task, m.live_task, m.live_run);
    if let Some((unit, used, limit)) = first_reached(&run_limits(run), &all, m.flying_run) {
        return Some(Reached { scope: Scope::Run, unit, used, limit });
    }
    first_reached(&task_limits(run, task, role), &mine, m.flying_task).map(|(unit, used, limit)| Reached { scope: Scope::Task, unit, used, limit })
}

/// Make a note when what was just counted is beyond a limit (section 17.3): once per holder and unit, kept up to date.
pub fn note_over(run: &mut Run, task: &str, role: Role) {
    let (mine, all) = used_of(run, task, 0, 0);
    let mut found: Vec<Over> = Vec::new();
    for (scope, limits, used) in [(Scope::Run, run_limits(run), all), (Scope::Task, task_limits(run, task, role), mine)] {
        for unit in Unit::ALL {
            if let Some(limit) = limits.get(unit).filter(|l| used.past(unit, *l)) {
                found.push(Over { task: if scope == Scope::Run { String::new() } else { task.to_string() }, scope, unit, used: used.in_unit(unit), limit });
            }
        }
    }
    for f in found {
        let at = run.over.iter().position(|o| o.scope == f.scope && o.unit == f.unit && o.task == f.task);
        match at {
            Some(i) => run.over[i] = f,
            None if run.over.len() < MAX_OVER => run.over.push(f),
            None => {}
        }
    }
}

impl Definition {
    /// The ranges of the `budget` of the definition and of its steps.
    pub fn check_budget(&self) -> Result<(), String> {
        self.budget.check()?;
        for (i, s) in self.steps.iter().enumerate() {
            s.budget.check(&format!("steps[{i}].budget"))?;
            if s.role == Role::Orchestrator && !s.budget.is_none() {
                return Err(format!("steps[{i}].budget: the orchestrator step has no worker, so nothing to limit"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totals(requests: u64, tokens: u64, seconds: u64) -> Totals {
        Totals { requests: Some(requests), input_tokens: Some(tokens), output_tokens: Some(0), seconds, ..Default::default() }
    }

    #[test]
    fn a_unit_is_reached_exactly_at_its_limit_and_minutes_are_seconds_over_sixty() {
        let l = Limits { requests: Some(3), tokens: Some(100), minutes: Some(2) };
        assert_eq!(first_reached(&l, &Used::of(&totals(2, 99, 119), 0), 0), None);
        assert_eq!(first_reached(&l, &Used::of(&totals(3, 0, 0), 0), 0), Some((Unit::Requests, 3, 3)));
        assert_eq!(first_reached(&l, &Used::of(&totals(0, 100, 0), 0), 0), Some((Unit::Tokens, 100, 100)));
        assert_eq!(first_reached(&l, &Used::of(&totals(0, 0, 100), 20), 0), Some((Unit::Minutes, 2, 2)), "the workers running now count");
        assert_eq!(first_reached(&l, &Used::of(&totals(2, 0, 0), 0), 1), Some((Unit::Requests, 3, 3)), "a request in flight takes the last one");
        assert_eq!(first_reached(&Limits::default(), &Used::of(&totals(9, 9, 9), 0), 5), None, "no limit is no limit");
    }

    #[test]
    fn the_ranges_name_the_field_and_a_step_budget_is_checked_too() {
        let b = Budget { task: Limits { requests: Some(0), ..Default::default() }, ..Default::default() };
        assert_eq!(b.check().unwrap_err(), "budget.task.requests: 1 to 1000000, not 0");
        assert_eq!(Budget { stall: Stall { repeats: Some(1), ..Default::default() }, ..Default::default() }.check().unwrap_err(), "budget.stall.repeats: 2 to 100, not 1");
        assert!(Budget { run: Limits { minutes: Some(MAX_MINUTES + 1), ..Default::default() }, ..Default::default() }.check().unwrap_err().starts_with("budget.run.minutes: 1 to 100000"));
        assert!(Budget::default().check().is_ok() && Budget::default().is_empty());
    }

    #[test]
    fn limits_combine_unit_by_unit() {
        let raised = Limits { requests: Some(90), ..Default::default() };
        let step = Limits { requests: Some(20), tokens: Some(5), ..Default::default() };
        let task = Limits { requests: Some(60), tokens: Some(9), minutes: Some(30) };
        assert_eq!(raised.or(step).or(task), Limits { requests: Some(90), tokens: Some(5), minutes: Some(30) });
    }

    #[test]
    fn a_hold_says_it_in_the_words_of_the_spec() {
        let h = Hold { kind: HoldKind::Budget, scope: Scope::Task, unit: "requests".into(), used: 40, limit: 40, over: 0 };
        assert_eq!((h.reason().as_str(), h.stopped_line().as_str()), ("budget: requests, used 40 of 40", "stopped at its budget: 40 of 40 requests"));
        let run = Hold { scope: Scope::Run, unit: "tokens".into(), used: 12400, limit: 12000, over: 400, ..h.clone() };
        assert_eq!(run.reason(), "budget: tokens of the whole run, used 12400 of 12000 (400 over the limit)");
        let s = Hold { kind: HoldKind::Stall, unit: "minutes".into(), used: 15, limit: 15, ..h };
        assert_eq!(s.reason(), "stalled: no progress for 15 minutes");
    }
}
