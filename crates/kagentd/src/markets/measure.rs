//! The conditions of the owner's rules (markets.md section 13.3), pure: one function reads a series of daily closes at its last point and says
//! whether the rule's condition holds, with the number and a sentence. Live evaluation and the backtest both call `measure`; the backtest hands
//! it only the days up to the day it stands on, so nothing here can look ahead. A hole in the data is never a price move: a window that is not
//! covered is "no reading", not a guess.

use chrono::{Datelike, NaiveDate};

use super::holdings::Pos;
use super::prices::Candle;
use super::rules::{Condition, Rule};
use super::texts::price;

/// A window needs this share of its calendar days present.
const COVER: f64 = 0.6;
/// History must reach back to within this many days of a window's start.
const REACH: i64 = 3;
/// A reference close may be this many days older than its target day.
const NEAR: i64 = 4;

/// One daily close. `day` is a day number (days since 0001-01-01), so the arithmetic is plain.
#[derive(Debug, Clone, PartialEq)]
pub struct Pt {
    pub day: i64,
    pub close: f64,
    pub volume: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub fired: bool,
    /// The measured number (a percent, a price or a ratio).
    pub value: f64,
    /// The sentence, with its numbers, that the alert and the page quote.
    pub text: String,
}

pub fn day_num(day: &str) -> Option<i64> {
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok().map(|d| i64::from(d.num_days_from_ce()))
}

pub fn day_str(n: i64) -> String {
    i32::try_from(n).ok().and_then(NaiveDate::from_num_days_from_ce_opt).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// The usable closes of `candles`, oldest first, one per day, and how many candles were left out (a price that is not finite, zero or negative,
/// a day that cannot be read).
pub fn clean(candles: &[Candle]) -> (Vec<Pt>, usize) {
    let mut out: Vec<Pt> = Vec::with_capacity(candles.len());
    let mut skipped = 0;
    for c in candles {
        match day_num(&c.day) {
            Some(day) if c.close.is_finite() && c.close > 0.0 => out.push(Pt { day, close: c.close, volume: Some(c.volume).filter(|v| v.is_finite() && *v >= 0.0) }),
            _ => skipped += 1,
        }
    }
    out.sort_by_key(|p| p.day);
    out.dedup_by_key(|p| p.day);
    (out, skipped)
}

fn pct(x: f64) -> String {
    format!("{x:.1}")
}

/// The points of the last `days` calendar days ending at `end`, or why there are not enough.
fn window(series: &[Pt], end: i64, days: i64) -> Result<&[Pt], String> {
    let first = series.first().ok_or("no history")?;
    let start = end - days + 1;
    if first.day > start + REACH {
        return Err(format!("needs {days} days of history; has {}", end - first.day + 1));
    }
    let from = series.partition_point(|p| p.day < start);
    let to = series.partition_point(|p| p.day <= end);
    let w = &series[from..to];
    if (w.len() as f64) < (COVER * days as f64).ceil().max(2.0) {
        return Err(format!("only {} of the last {days} days have a close", w.len()));
    }
    Ok(w)
}

/// The last close at or before `target`, when it is at most `NEAR` days older.
fn near(series: &[Pt], target: i64) -> Result<&Pt, String> {
    let i = series.partition_point(|p| p.day <= target);
    series[..i].last().filter(|p| target - p.day <= NEAR).ok_or_else(|| format!("no close near {}", day_str(target)))
}

fn sd(returns: &[f64]) -> f64 {
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    (returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (returns.len() - 1) as f64).sqrt()
}

/// Daily changes inside `w`; a step over more than `NEAR` days is not a daily change and is skipped.
fn returns(series: &[Pt], end: i64, days: i64) -> Vec<f64> {
    let start = end - days + 1;
    series.windows(2).filter(|p| p[1].day >= start && p[1].day <= end && p[1].day - p[0].day <= NEAR).map(|p| (p[1].close - p[0].close) / p[0].close).collect()
}

/// The reading of `rule` at the last point of `series` (oldest first, cleaned). `Err` is why there is none: not enough history, a hole, no movement.
#[cfg(test)]
pub fn measure(series: &[Pt], rule: &Rule) -> Result<Reading, String> {
    measure_with(series, rule, None)
}

/// The same, with the position a rule on the owner's holdings reads (markets.md 14.5); the other conditions ignore it.
pub fn measure_with(series: &[Pt], rule: &Rule, pos: Option<&Pos>) -> Result<Reading, String> {
    let cur = series.last().ok_or("there is no stored daily history yet")?;
    if rule.condition.is_position() {
        return super::measure_pos::reading(cur, rule, pos.ok_or_else(|| super::measure_pos::none(&rule.ticker))?);
    }
    let (p, t, v, d) = (cur.close, rule.ticker.as_str(), rule.value, i64::from(rule.days));
    let fmt = |x: f64| price(x);
    match rule.condition {
        Condition::Drawdown => {
            let w = window(series, cur.day, d)?;
            let hi = w.iter().fold(&w[0], |a, b| if b.close > a.close { b } else { a });
            let dd = (hi.close - p) / hi.close * 100.0;
            Ok(Reading { fired: dd >= v, value: dd, text: format!("{t} {} is {} % below its highest close of the last {d} days ({} on {})", fmt(p), pct(dd), fmt(hi.close), day_str(hi.day)) })
        }
        Condition::Fall | Condition::Rise => {
            let r = near(series, cur.day - d)?;
            let ch = (p - r.close) / r.close * 100.0;
            let fired = if rule.condition == Condition::Fall { ch <= -v } else { ch >= v };
            Ok(Reading { fired, value: ch, text: format!("{t} {} is {} % {} than its close {d} days ago ({} on {})", fmt(p), pct(ch.abs()), if ch < 0.0 { "lower" } else { "higher" }, fmt(r.close), day_str(r.day)) })
        }
        Condition::PriceBelow | Condition::PriceAbove => {
            let fired = if rule.condition == Condition::PriceBelow { p <= v } else { p >= v };
            Ok(Reading { fired, value: p, text: format!("{t} is at {}; your line is {}", fmt(p), fmt(v)) })
        }
        Condition::BelowAverage | Condition::AboveAverage => {
            let w = window(series, cur.day, d)?;
            let avg = w.iter().map(|x| x.close).sum::<f64>() / w.len() as f64;
            let diff = (p - avg) / avg * 100.0;
            let fired = match (rule.condition, v == 0.0) {
                (Condition::BelowAverage, true) => p < avg,
                (Condition::BelowAverage, false) => diff <= -v,
                (_, true) => p > avg,
                _ => diff >= v,
            };
            Ok(Reading { fired, value: diff, text: format!("{t} {} is {} % {} its average close of the last {d} days ({})", fmt(p), pct(diff.abs()), if diff < 0.0 { "under" } else { "over" }, fmt(avg)) })
        }
        Condition::VolatilityRatio => {
            window(series, cur.day - d, d).map_err(|e| format!("for the {d} days before the window: {e}"))?;
            let (now, before) = (returns(series, cur.day, d), returns(series, cur.day - d, d));
            if now.len() < 5 || before.len() < 5 {
                return Err(format!("needs at least 5 daily changes in each of two {d}-day windows; has {} and {}", now.len(), before.len()));
            }
            let (s1, s0) = (sd(&now), sd(&before));
            if s0.is_nan() || s0 <= 1e-12 {
                return Err(format!("the price did not move in the {d} days before; a ratio needs movement"));
            }
            let ratio = s1 / s0;
            Ok(Reading { fired: ratio >= v, value: ratio, text: format!("{t}: daily changes over the last {d} days vary {ratio:.1} times as much as in the {d} days before ({} % against {} %)", pct(s1 * 100.0), pct(s0 * 100.0)) })
        }
        Condition::VolumeRatio => {
            let last = series.iter().rev().find(|x| x.volume.is_some()).ok_or("no volume in the stored history")?;
            let w = window(&series[..series.partition_point(|x| x.day < last.day)], last.day - 1, d)?;
            let vols: Vec<f64> = w.iter().filter_map(|x| x.volume).collect();
            let avg = vols.iter().sum::<f64>() / vols.len().max(1) as f64;
            if avg.is_nan() || avg <= 0.0 {
                return Err(format!("the average volume of the {d} days before {} is zero; a ratio needs volume", day_str(last.day)));
            }
            let ratio = last.volume.unwrap_or(0.0) / avg;
            Ok(Reading { fired: ratio >= v, value: ratio, text: format!("{t}: volume of {} was {ratio:.1} times the average of the {d} days before it", day_str(last.day)) })
        }
        Condition::PositionGainPct | Condition::PositionGainMoney | Condition::StopDistance => unreachable!("rules on a position return above"),
    }
}

#[cfg(test)]
pub(crate) mod tests;
