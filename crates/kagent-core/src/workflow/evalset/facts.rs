//! The recorded facts of a source run and of its replay, side by side (workflows.md section 32.6). Pure: it takes scorecard rows. A value that
//! was not reported is `None` and stays `None`, never 0; a total counts only the pairs where both sides reported the number. No rate, no rank.

use serde::Serialize;

use crate::workflow::definition::Role;
use crate::workflow::scorecard::{Row, MIN_SAMPLES};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Numbers {
    pub outcome: Option<String>,
    pub rounds: Option<u64>,
    /// Passed at round 1 (1) or not (0); the implementer's.
    pub first_pass: Option<u64>,
    /// Required checks that did not pass; unknown when none ran.
    pub checks_failed: Option<u64>,
    pub attempts: Option<u64>,
    pub requests: Option<u64>,
    /// Input and output together; unknown unless both were reported.
    pub tokens: Option<u64>,
    pub seconds: Option<u64>,
}

impl Numbers {
    /// `judged`: a reviewer gave a verdict on the task, on the same side; without one there is no first pass to report.
    fn of(row: &Row, judged: bool) -> Self {
        let implementer = row.role == Role::Implementer.word();
        let own = |n: u32| implementer.then_some(u64::from(n));
        Self {
            outcome: Some(row.outcome.clone()),
            rounds: Some(u64::from(row.rounds)),
            first_pass: (implementer && judged).then_some(u64::from(row.first_pass)),
            checks_failed: own(row.checks_failed).filter(|_| row.checks_run > 0),
            attempts: own(row.attempts),
            requests: row.requests,
            tokens: row.input_tokens.zip(row.output_tokens).map(|(i, o)| i.saturating_add(o)),
            seconds: Some(row.seconds),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub source: String,
    pub replay: Option<String>,
    pub task: String,
    pub role: String,
    pub before: Numbers,
    pub after: Numbers,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Total {
    pub role: String,
    /// The JSON name of the field of `Numbers`.
    pub metric: &'static str,
    /// `None` when no pair has the number on both sides.
    pub before: Option<u64>,
    pub after: Option<u64>,
    pub pairs: u32,
    /// Task pairs left out because a side did not report the number.
    pub missing: u32,
    pub too_few: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub lines: Vec<Line>,
    pub totals: Vec<Total>,
}

/// One source run and its replay (none yet, or none at all), as their rows.
pub struct Pair {
    pub source: String,
    pub replay: Option<String>,
    pub before: Vec<Row>,
    pub after: Vec<Row>,
}

type Metric = (&'static str, fn(&Numbers) -> Option<u64>);

const METRICS: [Metric; 7] = [
    ("rounds", |n| n.rounds),
    ("firstPass", |n| n.first_pass),
    ("checksFailed", |n| n.checks_failed),
    ("attempts", |n| n.attempts),
    ("requests", |n| n.requests),
    ("tokens", |n| n.tokens),
    ("seconds", |n| n.seconds),
];

const ROLES: [Role; 2] = [Role::Implementer, Role::Reviewer];

pub fn side_by_side(pairs: &[Pair]) -> Facts {
    let mut lines = Vec::new();
    for pair in pairs {
        // Every task and role that either side has.
        let mut keys: Vec<(&str, &str)> = Vec::new();
        for row in pair.before.iter().chain(&pair.after).filter(|r| ROLES.iter().any(|role| r.role == role.word())) {
            if !keys.contains(&(row.task.as_str(), row.role.as_str())) {
                keys.push((&row.task, &row.role));
            }
        }
        for (task, role) in keys {
            let numbers = |rows: &[Row]| {
                let judged = rows.iter().any(|r| r.task == task && r.role == Role::Reviewer.word() && r.passes_given + r.changes_received > 0);
                rows.iter().find(|r| r.task == task && r.role == role).map(|r| Numbers::of(r, judged)).unwrap_or_default()
            };
            lines.push(Line { source: pair.source.clone(), replay: pair.replay.clone(), task: task.into(), role: role.into(), before: numbers(&pair.before), after: numbers(&pair.after) });
        }
    }
    let mut totals = Vec::new();
    for role in ROLES {
        let of_role: Vec<&Line> = lines.iter().filter(|l| l.role == role.word()).collect();
        for (metric, get) in METRICS {
            // A number the role never has is no line of totals.
            if of_role.iter().all(|l| get(&l.before).is_none() && get(&l.after).is_none()) {
                continue;
            }
            let both: Vec<(u64, u64)> = of_role.iter().filter_map(|l| get(&l.before).zip(get(&l.after))).collect();
            let count = both.len() as u32;
            let sum = |side: fn(&(u64, u64)) -> u64| (count > 0).then(|| both.iter().map(side).fold(0u64, u64::saturating_add));
            totals.push(Total { role: role.word().into(), metric, before: sum(|p| p.0), after: sum(|p| p.1), pairs: count, missing: of_role.len() as u32 - count, too_few: count < MIN_SAMPLES });
        }
    }
    Facts { lines, totals }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(task: &str, requests: Option<u64>) -> Row {
        Row { task: task.into(), role: "implementer".into(), outcome: "done".into(), rounds: 1, requests, ..Row::default() }
    }

    fn pair(before: Vec<Row>, after: Vec<Row>) -> Pair {
        Pair { source: "run_a".into(), replay: Some("run_b".into()), before, after }
    }

    fn total(f: &Facts, metric: &str) -> Total {
        f.totals.iter().find(|t| t.metric == metric).unwrap_or_else(|| panic!("no total of {metric}")).clone()
    }

    #[test]
    fn a_missing_value_stays_missing_and_is_not_in_the_total() {
        let f = side_by_side(&[pair(vec![row("T1", Some(7)), row("T2", Some(5))], vec![row("T1", Some(3)), row("T2", None)])]);
        assert_eq!(f.lines[1].after.requests, None, "not reported, never 0");
        let t = total(&f, "requests");
        assert_eq!((t.before, t.after, t.pairs, t.missing), (Some(7), Some(3), 1, 1));
        // Nobody ran a check and nobody reported tokens: no total, and no zero.
        assert!(f.lines.iter().all(|l| l.before.checks_failed.is_none() && l.before.tokens.is_none()));
        assert!(f.totals.iter().all(|t| t.metric != "checksFailed" && t.metric != "tokens"));
        // One of input and output is not the tokens.
        let half = side_by_side(&[pair(vec![Row { input_tokens: Some(9), ..row("T1", None) }], vec![])]);
        assert_eq!(half.lines[0].before.tokens, None);
    }

    #[test]
    fn pairs_and_missing_are_counted() {
        let tasks = ["T1", "T2", "T3"];
        let before: Vec<Row> = tasks.iter().map(|t| row(t, Some(2))).collect();
        let after = vec![row("T1", Some(1))];
        let f = side_by_side(&[pair(before, after), Pair { source: "run_c".into(), replay: None, before: vec![row("T1", Some(100))], after: vec![] }]);
        let t = total(&f, "rounds");
        assert_eq!((f.lines.len(), t.pairs, t.missing, t.before, t.after), (4, 1, 3, Some(1), Some(1)));
        assert_eq!(f.lines[3].after, Numbers::default(), "a replay that does not exist has no number");
        // A side that nobody has: the total says nothing.
        let none = side_by_side(&[pair(vec![row("T1", Some(2))], vec![])]);
        let t = total(&none, "requests");
        assert_eq!((t.before, t.after, t.pairs, t.missing), (None, None, 0, 1));
    }

    #[test]
    fn under_five_pairs_says_too_few() {
        let rows = |n: usize| (0..n).map(|i| row(&format!("T{i}"), Some(1))).collect::<Vec<_>>();
        assert!(total(&side_by_side(&[pair(rows(4), rows(4))]), "requests").too_few);
        assert!(!total(&side_by_side(&[pair(rows(5), rows(5))]), "requests").too_few);
    }

    #[test]
    fn first_pass_is_not_reported_where_no_reviewer_took_part() {
        let alone = side_by_side(&[pair(vec![row("T1", None)], vec![row("T1", None)])]);
        assert_eq!((alone.lines[0].before.first_pass, alone.lines[0].after.first_pass), (None, None), "never an invented 0");
        assert!(alone.totals.iter().all(|t| t.metric != "firstPass"));
        let judge = |verdicts: u32| Row { role: "reviewer".into(), passes_given: verdicts, ..row("T1", None) };
        let passed = Row { first_pass: true, ..row("T1", None) };
        let f = side_by_side(&[pair(vec![passed, judge(1)], vec![row("T1", None), judge(0)])]);
        assert_eq!((f.lines[0].before.first_pass, f.lines[0].after.first_pass), (Some(1), None), "a reviewer that gave no verdict judged nothing");
    }
}
