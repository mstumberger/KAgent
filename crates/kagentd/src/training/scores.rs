//! The numbers of an evaluation and the rule of the offer (training.md section 12). Integer arithmetic: a comparison of percentages never
//! depends on rounding.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// At least this many held-out tasks must be scored for a verdict.
pub const MIN_TASKS: usize = 20;
/// The trained model's pass rate must be at least this many percentage points above the base's.
pub const MARGIN_POINTS: i64 = 5;
/// The general tasks may fall by at most this many percentage points.
pub const GENERAL_TOLERANCE_POINTS: i64 = 10;

/// One answer, checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// `base` or `trained`.
    pub model: String,
    /// `heldout` or `general`.
    pub set: String,
    pub task: String,
    pub concept: String,
    pub pass: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    pub n: usize,
    pub base: usize,
    pub trained: usize,
}

/// The tasks both models answered in `set`: how many, and how many each passed.
pub fn tally(rows: &[Row], set: &str) -> Tally {
    let ids = |model: &str| -> BTreeMap<&str, bool> { rows.iter().filter(|r| r.set == set && r.model == model).map(|r| (r.task.as_str(), r.pass)).collect() };
    let (base, trained) = (ids("base"), ids("trained"));
    let both: Vec<&str> = base.keys().filter(|k| trained.contains_key(*k)).copied().collect();
    Tally { n: both.len(), base: both.iter().filter(|k| base[*k]).count(), trained: both.iter().filter(|k| trained[*k]).count() }
}

fn points(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        (num as f64 * 1000.0 / den as f64).round() / 10.0
    }
}

/// The page's table: held-out per concept, the general tasks, and the change in percentage points.
pub fn report(rows: &[Row]) -> Value {
    let (h, g) = (tally(rows, "heldout"), tally(rows, "general"));
    let mut concepts: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    let seen: std::collections::HashSet<&str> = rows.iter().filter(|r| r.set == "heldout" && r.model == "trained").map(|r| r.task.as_str()).collect();
    for r in rows.iter().filter(|r| r.set == "heldout" && seen.contains(r.task.as_str())) {
        let e = concepts.entry(r.concept.as_str()).or_default();
        if r.model == "base" {
            e.0 += 1;
            e.1 += r.pass as usize;
        } else {
            e.2 += r.pass as usize;
        }
    }
    json!({
        "heldout": {"n": h.n, "base": h.base, "trained": h.trained, "baseRate": points(h.base, h.n), "trainedRate": points(h.trained, h.n), "changePoints": points(h.trained, h.n) - points(h.base, h.n),
                    "perConcept": concepts.into_iter().map(|(c, (n, b, t))| json!({"concept": c, "n": n, "base": b, "trained": t})).collect::<Vec<_>>()},
        "general": {"n": g.n, "base": g.base, "trained": g.trained, "baseRate": points(g.base, g.n), "trainedRate": points(g.trained, g.n), "changePoints": points(g.trained, g.n) - points(g.base, g.n)},
        "rule": {"minTasks": MIN_TASKS, "marginPoints": MARGIN_POINTS, "generalTolerancePoints": GENERAL_TOLERANCE_POINTS},
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub offered: bool,
    pub reasons: Vec<String>,
}

/// Whether the trained model is offered: it beats its base by the margin on enough held-out tasks, the general tasks did not fall more than
/// the tolerance, the run is not a try of the pipeline. The reasons say which conditions failed, or what was won.
pub fn decide(rows: &[Row], try_pipeline: bool) -> Offer {
    let (h, g) = (tally(rows, "heldout"), tally(rows, "general"));
    let mut why = Vec::new();
    if try_pipeline {
        why.push("this was a try of the pipeline: it is never offered".to_string());
    }
    if h.n < MIN_TASKS {
        why.push(format!("only {} held-out tasks were scored: at least {MIN_TASKS} are needed to judge", h.n));
    } else if (h.trained as i64 - h.base as i64) * 100 < MARGIN_POINTS * h.n as i64 {
        why.push(format!("the trained model passed {} of {} held-out tasks, the base {}: that is not {MARGIN_POINTS} points better", h.trained, h.n, h.base));
    }
    if g.n > 0 && (g.base as i64 - g.trained as i64) * 100 > GENERAL_TOLERANCE_POINTS * g.n as i64 {
        why.push(format!("the general tasks fell from {} to {} of {}: more than {GENERAL_TOLERANCE_POINTS} points worse", g.base, g.trained, g.n));
    }
    if why.is_empty() {
        why.push(format!("it passed {} of {} held-out tasks, the base {} ({:+.1} points); the general tasks went from {} to {} of {}", h.trained, h.n, h.base, points(h.trained, h.n) - points(h.base, h.n), g.base, g.trained, g.n));
        return Offer { offered: true, reasons: why };
    }
    Offer { offered: false, reasons: why }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows for `n` held-out tasks where the base passes the first `b` and the trained model the first `t`, and `gn` general tasks the same way.
    fn rows(n: usize, b: usize, t: usize, gn: usize, gb: usize, gt: usize) -> Vec<Row> {
        let mut v = Vec::new();
        for (set, count, pb, pt) in [("heldout", n, b, t), ("general", gn, gb, gt)] {
            for i in 0..count {
                for (model, pass) in [("base", i < pb), ("trained", i < pt)] {
                    v.push(Row { model: model.into(), set: set.into(), task: format!("{set}-{i}"), concept: format!("c{}", i % 3), pass, reason: String::new() });
                }
            }
        }
        v
    }

    #[test]
    fn a_model_that_beats_its_base_by_the_margin_is_offered() {
        let o = decide(&rows(40, 10, 13, 12, 9, 9), false);
        assert!(o.offered, "{o:?}");
        assert!(o.reasons[0].contains("13 of 40") && o.reasons[0].contains("+7.5"));
    }

    #[test]
    fn the_margin_is_five_points_exactly_and_not_less() {
        assert!(decide(&rows(40, 10, 12, 12, 9, 9), false).offered, "two more of 40 is exactly 5 points");
        let o = decide(&rows(40, 10, 11, 12, 9, 9), false);
        assert!(!o.offered && o.reasons[0].contains("not 5 points better"), "{o:?}");
        assert!(!decide(&rows(40, 10, 10, 12, 9, 9), false).offered, "no better");
        assert!(!decide(&rows(40, 10, 5, 12, 9, 9), false).offered, "worse");
    }

    #[test]
    fn too_few_held_out_tasks_cannot_be_judged() {
        let o = decide(&rows(19, 2, 15, 12, 9, 9), false);
        assert!(!o.offered && o.reasons[0].contains("only 19"), "{o:?}");
        assert!(decide(&rows(20, 2, 15, 12, 9, 9), false).offered);
    }

    #[test]
    fn a_fall_on_the_general_tasks_beyond_the_tolerance_stops_the_offer_and_a_small_one_does_not() {
        assert!(decide(&rows(40, 10, 20, 12, 9, 8), false).offered, "one of 12 is 8.3 points: inside 10");
        let o = decide(&rows(40, 10, 20, 12, 9, 7), false);
        assert!(!o.offered && o.reasons[0].contains("from 9 to 7 of 12"), "two of 12 is 16.7 points: outside {o:?}");
        assert!(decide(&rows(40, 10, 20, 12, 9, 12), false).offered, "better on both");
    }

    #[test]
    fn a_try_of_the_pipeline_is_never_offered_and_every_failed_condition_is_said() {
        let o = decide(&rows(40, 10, 30, 12, 9, 9), true);
        assert!(!o.offered && o.reasons.len() == 1);
        let o = decide(&rows(10, 5, 5, 12, 12, 0), false);
        assert_eq!(o.reasons.len(), 2, "{o:?}");
    }

    #[test]
    fn only_tasks_both_models_answered_count_and_the_report_has_the_table() {
        let mut r = rows(30, 12, 18, 12, 6, 6);
        r.retain(|x| !(x.model == "trained" && x.task == "heldout-29"));
        let t = tally(&r, "heldout");
        assert_eq!((t.n, t.base, t.trained), (29, 12, 18));
        let rep = report(&rows(30, 12, 18, 12, 6, 7));
        assert_eq!((rep["heldout"]["baseRate"].as_f64(), rep["heldout"]["trainedRate"].as_f64(), rep["heldout"]["changePoints"].as_f64().map(|c| (c * 10.0).round())), (Some(40.0), Some(60.0), Some(200.0)));
        assert_eq!(rep["general"]["changePoints"].as_f64().map(|c| c.round()), Some(8.0));
        let per: Vec<Value> = rep["heldout"]["perConcept"].as_array().unwrap().clone();
        assert_eq!(per.len(), 3);
        assert_eq!(per.iter().map(|c| c["n"].as_u64().unwrap()).sum::<u64>(), 30);
        assert_eq!(per.iter().map(|c| c["trained"].as_u64().unwrap()).sum::<u64>(), 18);
        assert_eq!(rep["rule"]["minTasks"], 20);
    }
}
