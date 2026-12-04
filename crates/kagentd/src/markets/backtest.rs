//! The backtest of an owner's rule on the stored daily history (markets.md section 13.5), pure. It walks the days oldest first, and at each day
//! `measure` is given the days up to and including that day only, so a later day cannot change an earlier reading. The gate is the live one
//! (`evaluate::step`), with the cooldown in whole days. Fees and slippage are not modelled, and every result says so.

use serde_json::{json, Value};

use super::evaluate::{step, RuleState};
use super::holdings::Pos;
use super::measure::{day_str, measure_with, Pt};
use super::rules::Rule;

pub const HORIZONS: [i64; 3] = [1, 5, 20];
/// A later close may be this many days after its target day.
const NEAR: i64 = 4;
/// Fewer cases than this say nothing.
pub const FEW: usize = 5;
const MAX_FIRES: usize = 200;
const MAX_POINTS: usize = 400;
/// |change| under this percent is "equal".
const EQUAL: f64 = 0.05;

pub const LIMITS: &str = "Past daily closes only. Fees and slippage are not modelled. A past result is not a forecast. Not advice.";

#[derive(Debug, Clone, PartialEq)]
pub struct Fire {
    pub day: i64,
    pub close: f64,
    pub reading: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dist {
    pub min: f64,
    pub p25: f64,
    pub median: f64,
    pub p75: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Horizon {
    pub days: i64,
    /// Cases that have a close `days` days later.
    pub n: usize,
    /// Cases without one: too recent, or a hole in the data.
    pub missing: usize,
    pub higher: usize,
    pub lower: usize,
    pub equal: usize,
    pub changes: Vec<f64>,
    pub dist: Option<Dist>,
    pub too_few: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Backtest {
    pub rule: String,
    pub words: String,
    pub ticker: String,
    pub first_day: String,
    pub last_day: String,
    pub candles: usize,
    pub skipped: usize,
    /// Days with a reading (the rest had too little history or a hole).
    pub evaluated: usize,
    pub fires: Vec<Fire>,
    pub horizons: Vec<Horizon>,
    /// The deepest close below a fire's close within the next 20 days, over the fires that have 20 days after them.
    pub worst_drawdown20: Option<f64>,
    pub notes: Vec<String>,
    pub series: Vec<(i64, f64)>,
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    let at = q * (sorted.len() - 1) as f64;
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (at - lo as f64)
}

fn dist(changes: &[f64]) -> Option<Dist> {
    if changes.is_empty() {
        return None;
    }
    let mut s = changes.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    Some(Dist { min: s[0], p25: percentile(&s, 0.25), median: percentile(&s, 0.5), p75: percentile(&s, 0.75), max: s[s.len() - 1] })
}

fn horizon(series: &[Pt], fires: &[Fire], days: i64) -> Horizon {
    let mut changes = Vec::new();
    for f in fires {
        let target = f.day + days;
        let at = series.partition_point(|p| p.day < target);
        if let Some(p) = series.get(at).filter(|p| p.day - target <= NEAR) {
            changes.push((p.close - f.close) / f.close * 100.0);
        }
    }
    let higher = changes.iter().filter(|c| **c >= EQUAL).count();
    let lower = changes.iter().filter(|c| **c <= -EQUAL).count();
    Horizon { days, n: changes.len(), missing: fires.len() - changes.len(), higher, lower, equal: changes.len() - higher - lower, dist: dist(&changes), too_few: changes.len() < FEW, changes }
}

fn worst_drawdown(series: &[Pt], fires: &[Fire]) -> Option<f64> {
    let last = series.last()?.day;
    fires
        .iter()
        .filter(|f| f.day + 20 <= last)
        .map(|f| series.iter().filter(|p| p.day > f.day && p.day <= f.day + 20).map(|p| (p.close - f.close) / f.close * 100.0).fold(0.0, f64::min))
        .reduce(f64::min)
}

fn thin(series: &[Pt]) -> Vec<(i64, f64)> {
    let step = series.len().div_ceil(MAX_POINTS).max(1);
    let mut out: Vec<(i64, f64)> = series.iter().step_by(step).map(|p| (p.day, p.close)).collect();
    if let Some(l) = series.last() {
        if out.last().is_none_or(|x| x.0 != l.day) {
            out.push((l.day, l.close));
        }
    }
    out
}

/// The walk. `series` is the cleaned stored history, oldest first; `skipped` is how many candles `clean` left out.
#[cfg(test)]
pub fn run(series: &[Pt], skipped: usize, rule: &Rule) -> Backtest {
    run_with(series, skipped, rule, None)
}

/// What a result of a rule on the owner's position says about itself (markets.md 14.6).
pub const POSITION_NOTE: &str = "as if you had held today's position (its quantity and average cost now, and your stop now) over the whole period; what you held then is not known";

/// The walk with the position a rule on holdings reads (the position as it is now, at every past close).
pub fn run_with(series: &[Pt], skipped: usize, rule: &Rule, pos: Option<&Pos>) -> Backtest {
    let cooldown = ((i64::from(rule.cooldown_hours) + 23) / 24).max(1) * 86_400;
    let mut state = RuleState::default();
    let (mut fires, mut evaluated) = (Vec::new(), 0);
    let mut why = "there is no stored daily history yet".to_string();
    for i in 0..series.len() {
        // Only what was known at the close of day `i`.
        let reading = measure_with(&series[..=i], rule, pos);
        match &reading {
            Ok(_) => evaluated += 1,
            Err(e) => why = e.clone(),
        }
        if step(&mut state, &reading, series[i].day * 86_400, cooldown) {
            if let Ok(r) = reading {
                fires.push(Fire { day: series[i].day, close: series[i].close, reading: r.text });
            }
        }
    }
    let span = match (series.first(), series.last()) {
        (Some(a), Some(b)) => b.day - a.day + 1,
        _ => 0,
    };
    let mut notes = Vec::new();
    if rule.condition.is_position() {
        notes.push(POSITION_NOTE.to_string());
    }
    if skipped > 0 {
        notes.push(format!("{skipped} candle{} with an unusable price {} left out", if skipped == 1 { "" } else { "s" }, if skipped == 1 { "was" } else { "were" }));
    }
    if evaluated == 0 {
        notes.push(format!("the rule could not be evaluated on this history: {why}"));
    } else if fires.is_empty() {
        notes.push(format!("the rule would not have fired in {span} days"));
    }
    let horizons = HORIZONS.iter().map(|h| horizon(series, &fires, *h)).collect();
    let worst_drawdown20 = worst_drawdown(series, &fires);
    let mut result = Backtest {
        rule: rule.text(),
        words: rule.words(),
        ticker: rule.ticker.clone(),
        first_day: series.first().map(|p| day_str(p.day)).unwrap_or_default(),
        last_day: series.last().map(|p| day_str(p.day)).unwrap_or_default(),
        candles: series.len(),
        skipped,
        evaluated,
        fires,
        horizons,
        worst_drawdown20,
        notes,
        series: thin(series),
    };
    if result.fires.len() > MAX_FIRES {
        result.notes.push(format!("the list shows the last {MAX_FIRES} of {} fires; the numbers use all of them", result.fires.len()));
    }
    result
}

impl Backtest {
    pub fn json(&self) -> Value {
        let fires = self.fires.len();
        let shown: Vec<Value> = self.fires.iter().skip(fires.saturating_sub(MAX_FIRES)).map(|f| json!({"day": day_str(f.day), "close": f.close, "reading": f.reading})).collect();
        let horizons: Vec<Value> = self
            .horizons
            .iter()
            .map(|h| {
                json!({"days": h.days, "n": h.n, "missing": h.missing, "higher": h.higher, "lower": h.lower, "equal": h.equal, "tooFew": h.too_few, "changes": h.changes,
                       "dist": h.dist.as_ref().map(|d| json!({"min": d.min, "p25": d.p25, "median": d.median, "p75": d.p75, "max": d.max}))})
            })
            .collect();
        json!({"ok": true, "rule": self.rule, "words": self.words, "ticker": self.ticker, "firstDay": self.first_day, "lastDay": self.last_day, "candles": self.candles, "skipped": self.skipped,
               "evaluated": self.evaluated, "fires": fires, "fireList": shown, "horizons": horizons, "worstDrawdown20": self.worst_drawdown20, "notes": self.notes,
               "series": self.series.iter().map(|(d, c)| json!({"day": day_str(*d), "close": c})).collect::<Vec<_>>(), "limits": LIMITS})
    }
}

#[cfg(test)]
pub(crate) mod tests;
