//! Notices at 70 % and 90 % of a budget (workflows.md section 17.12). Facts only: a holder (the run, a task) that has used so much of one
//! unit of one limit is told once per threshold and limit, and nothing else changes: no slowing, no other model.
//!
//! What was announced is kept on the run (`Run.warned`), under the run's lock with the state it was made from, so a restart does not say it
//! again. A raise gives the unit a new limit, which is a new key: the thresholds count again against the new limit.

use serde::{Deserialize, Serialize};

use super::budget::{self, Limits, Unit, Used};
use super::definition::Role;
use super::engine::Engine;
use super::model::{Run, TaskState};
use super::usage::{MAX_REQUESTS, MAX_TOKENS};
use crate::protocol::AgentEvent;

/// The thresholds, in percent of a limit.
pub const LEVELS: [u8; 2] = [70, 90];

/// The highest threshold announced for a unit of a holder, at that limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Warned {
    /// Empty for the run's.
    pub task: String,
    pub unit: Unit,
    pub level: u8,
    pub limit: u64,
}

/// A notice to send, made by `collect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub task: String,
    pub title: String,
    pub unit: Unit,
    pub level: u8,
    pub used: u64,
    pub limit: u64,
}

impl Warning {
    fn left(&self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    pub fn text(&self, run_title: &str) -> String {
        let who = if self.task.is_empty() { "the run".to_string() } else { format!("task {} \"{}\"", self.task, self.title) };
        format!("Run \"{run_title}\": {who} has used {}% of its {} budget: {} of {}, {} left.", self.level, self.unit.word(), self.used, self.limit, self.left())
    }
}

/// The highest threshold that `used` has reached of `limit` (`None` below the first).
fn reached_level(used: &Used, unit: Unit, limit: u64) -> Option<u8> {
    let (have, cap) = match unit {
        Unit::Minutes => (used.seconds as u128, limit as u128 * 60),
        _ => (used.in_unit(unit) as u128, limit as u128),
    };
    LEVELS.into_iter().rev().find(|l| have * 100 >= cap * *l as u128)
}

/// The notices due now for one holder; `warned` is updated for what is recorded (also what is passed over silently).
fn holder(warned: &mut Vec<Warned>, task: &str, title: &str, limits: &Limits, used: &Used, out: &mut Vec<Warning>) {
    for unit in Unit::ALL {
        let Some(limit) = limits.get(unit) else { continue };
        let at = warned.iter().position(|w| w.task == task && w.unit == unit);
        // A raised (or lowered) limit is a new one: what was said of the old one does not count.
        let done = at.map(|i| &warned[i]).filter(|w| w.limit == limit).map_or(0, |w| w.level);
        let Some(level) = reached_level(used, unit, limit).filter(|l| *l > done) else { continue };
        let entry = Warned { task: task.into(), unit, level, limit };
        match at {
            Some(i) => warned[i] = entry,
            None => warned.push(entry),
        }
        // At or past the limit the park (or the overshoot line) says it: no notice of a threshold on top of that. Both thresholds in
        // one jump are one notice, the higher.
        if !used.reached(unit, limit, 0) {
            out.push(Warning { task: task.into(), title: title.into(), unit, level, used: used.in_unit(unit), limit });
        }
    }
}

/// What a task is limited by now: the reviewer's while it is in review.
fn role_of(state: TaskState) -> Role {
    if state == TaskState::InReview {
        Role::Reviewer
    } else {
        Role::Implementer
    }
}

/// Whether the run has any limit at all (the common case has none, and then nothing here costs a lock).
fn limited(run: &Run) -> bool {
    !budget::run_limits(run).is_none() || !run.definition.budget.task.is_none() || !run.raised.tasks.is_empty() || run.definition.steps.iter().any(|s| !s.budget.is_none())
}

/// The notices due for `run`, recorded in `run.warned`. `used` gives what a holder has used now (`None`: the run), so the caller adds the
/// minutes of workers that run now and what a coder's stream counted.
pub(super) fn collect(run: &mut Run, used: &dyn Fn(&Run, Option<&str>) -> Used) -> Vec<Warning> {
    if !limited(run) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut warned = std::mem::take(&mut run.warned);
    holder(&mut warned, "", "", &budget::run_limits(run), &used(run, None), &mut out);
    for t in &run.tasks {
        holder(&mut warned, &t.id, &t.title, &budget::task_limits(run, &t.id, role_of(t.state)), &used(run, Some(&t.id)), &mut out);
    }
    run.warned = warned;
    out
}

/// The threshold announced for a unit of a holder at its limit now (what the page marks and `workflow_status` says).
pub fn level_of(run: &Run, task: &str, unit: Unit, limit: u64) -> Option<u8> {
    run.warned.iter().find(|w| w.task == task && w.unit == unit && w.limit == limit).map(|w| w.level)
}

impl Engine {
    /// What a holder has used now (`Some("")`: the planner): the totals, the seconds of the workers running now, and what the streams of coders have counted and the
    /// tool's own report has not replaced yet (workflows.md section 17.4).
    pub(super) fn used_now(&self, run: &Run, task: Option<&str>) -> Used {
        let now = self.now();
        let totals = match task {
            None => &run.usage,
            Some("") => &run.planner_usage,
            Some(t) => match run.task(t) {
                Some(t) => &t.usage,
                None => return Used::default(),
            },
        };
        let mut used = Used::of(totals, self.live_seconds(&run.id, task, now));
        let live = self.gate.live.lock().unwrap();
        let streamed = self.gate.streamed.lock().unwrap();
        for (session, _) in live.iter().filter(|(_, l)| l.run == run.id && l.coder && task.is_none_or(|t| l.task == t)) {
            if let Some(s) = streamed.get(session) {
                let tokens = |n: Option<u64>| n.filter(|n| *n <= MAX_TOKENS).unwrap_or(0);
                used.requests = used.requests.saturating_add(s.requests.min(MAX_REQUESTS));
                used.tokens = used.tokens.saturating_add(tokens(s.input_tokens)).saturating_add(tokens(s.output_tokens));
            }
        }
        used
    }

    /// Look at the run's budgets now and say what crossed a threshold; used where a count changes without the run being modified (a coder's
    /// stream, the driver's wake). Nothing is saved when nothing is due.
    pub(super) fn warn_budgets(&self, id: &str) {
        let Some(mut run) = self.get(id) else { return };
        if !collect(&mut run, &|r, t| self.used_now(r, t)).is_empty() {
            let _ = self.modify(id, |_| ());
        }
    }

    /// Send the notices `collect` made, after the run's lock was let go.
    pub(super) fn send_warnings(&self, run: &Run, warnings: Vec<Warning>) {
        for w in warnings {
            let holder = if w.task.is_empty() { "run" } else { w.task.as_str() };
            let level = if w.level >= 90 { "warn" } else { "info" };
            self.agent.emit(AgentEvent::keyed_notice(level, w.text(&run.title), format!("run:{}:budgetwarn:{holder}:{}:{}", run.id, w.unit.word(), w.level)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(requests: u64, seconds: u64) -> Used {
        Used { requests, tokens: 0, seconds }
    }

    #[test]
    fn a_threshold_is_reached_exactly_and_minutes_are_compared_in_seconds() {
        assert_eq!(reached_level(&used(6, 0), Unit::Requests, 10), None);
        assert_eq!(reached_level(&used(7, 0), Unit::Requests, 10), Some(70));
        assert_eq!(reached_level(&used(9, 0), Unit::Requests, 10), Some(90));
        assert_eq!(reached_level(&used(0, 1259), Unit::Minutes, 30), None);
        assert_eq!(reached_level(&used(0, 1260), Unit::Minutes, 30), Some(70));
    }

    #[test]
    fn each_threshold_once_per_limit_one_notice_for_a_jump_and_none_at_the_limit() {
        let limits = Limits { requests: Some(10), ..Default::default() };
        let (mut warned, mut out) = (Vec::new(), Vec::new());
        for n in [1, 6, 7, 7, 8, 9, 9] {
            holder(&mut warned, "T1", "t", &limits, &used(n, 0), &mut out);
        }
        assert_eq!(out.iter().map(|w| (w.level, w.used)).collect::<Vec<_>>(), [(70, 7), (90, 9)]);
        // A raise is a new limit: the thresholds count again.
        let raised = Limits { requests: Some(20), ..Default::default() };
        holder(&mut warned, "T1", "t", &raised, &used(9, 0), &mut out);
        assert_eq!(out.len(), 2, "9 of 20 is below 70 %");
        holder(&mut warned, "T1", "t", &raised, &used(14, 0), &mut out);
        assert_eq!(out.last().map(|w| (w.level, w.limit)), Some((70, 20)));
        // A jump over both thresholds is one notice, the higher; reaching the limit is the park's to say.
        let (mut warned, mut out) = (Vec::new(), Vec::new());
        holder(&mut warned, "", "", &limits, &used(9, 0), &mut out);
        holder(&mut warned, "", "", &limits, &used(10, 0), &mut out);
        assert_eq!(out.iter().map(|w| w.level).collect::<Vec<_>>(), [90]);
        let (mut warned, mut out) = (Vec::new(), Vec::new());
        holder(&mut warned, "", "", &limits, &used(12, 0), &mut out);
        assert!(out.is_empty() && warned.len() == 1, "past the limit: recorded, not announced");
    }
}
