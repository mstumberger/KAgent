//! The numbers an alert of an owner's rule carries (markets.md section 13.4): what the rule measured now, and what the stored history says about
//! the same rule in the past, as plain counts with the sample size always shown. Never a forecast: the lines say what happened, not what comes.

use super::backtest::{self, run_with, Backtest, Horizon};
#[cfg(test)]
use super::backtest::run;
use super::guard::{quote, seal};
use super::measure::{clean, Reading};
use super::rules::Rule;
use super::Markets;

/// 1461 as `1,461`.
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn outcome(h: &Horizon, fires: usize) -> String {
    let d = h.days;
    let days = if d == 1 { "day" } else { "days" };
    if h.too_few {
        return format!("After {d} {days}: only {} of {} had a close {d} {days} later; too few to say anything.", h.n, plural(fires, "case", "cases"));
    }
    let dist = h.dist.as_ref().expect("a horizon with cases has numbers");
    let cases = if h.missing == 0 { plural(h.n, "case", "cases") } else { format!("{} of {} had data after them", h.n, plural(fires, "case", "cases")) };
    format!("After {d} {days} ({cases}): higher {}, lower {}, equal {}; median {:+.1} %, worst {:+.1} %.", h.higher, h.lower, h.equal, dist.median, dist.min)
}

/// The lines for a result of the backtest over the history that ended before today.
pub fn past_lines(b: &Backtest) -> Vec<String> {
    let mut out = vec![format!("Stored history: {} daily closes, {} to {}.", thousands(b.candles), b.first_day, b.last_day)];
    let n = b.fires.len();
    if b.evaluated == 0 {
        out.push(format!("The rule could not be tried on that history: {}.", b.notes.last().map(|s| s.trim_start_matches("the rule could not be evaluated on this history: ")).unwrap_or("not enough data")));
    } else if n < backtest::FEW {
        out.push(format!("Same rule in that history: {}. Only {}: too few to say anything.", plural(n, "time", "times"), plural(n, "past case", "past cases")));
    } else {
        out.push(format!("Same rule in that history: {}.", plural(n, "time", "times")));
        for h in b.horizons.iter().filter(|h| h.days == 5 || h.days == 20) {
            out.push(outcome(h, n));
        }
        if let Some(w) = b.worst_drawdown20 {
            out.push(format!("Deepest close below the price of the day it fired within 20 days: {w:+.1} % (worst of the cases that have 20 days after them)."));
        }
    }
    out.push("Daily closes only, no fees or slippage. Past cases are not a forecast.".into());
    out
}

/// The backtest as the tool and the page's text give it: every number defined in 13.5, sealed. `name` is the owner's own name for the rule.
pub fn backtest_text(b: &Backtest, name: &str) -> String {
    let mut out = format!("Backtest of {} ({}): {}.\nStored history: {} daily closes, {} to {}.", quote(name), b.rule, b.words, thousands(b.candles), b.first_day, b.last_day);
    if b.evaluated == 0 {
        out.push_str(&format!("\n{}.", b.notes.last().cloned().unwrap_or_default()));
    } else {
        out.push_str(&format!("\nThe rule fired {} in that history.", plural(b.fires.len(), "time", "times")));
        for h in &b.horizons {
            if h.n == 0 {
                out.push_str(&format!("\nAfter {} day{}: no case has a close that far after it.", h.days, if h.days == 1 { "" } else { "s" }));
            } else if h.too_few {
                out.push_str(&format!("\nAfter {} day{}: {} (too few to say anything): changes {}.", h.days, if h.days == 1 { "" } else { "s" }, plural(h.n, "case", "cases"), h.changes.iter().map(|c| format!("{c:+.1} %")).collect::<Vec<_>>().join(", ")));
            } else {
                out.push('\n');
                out.push_str(&outcome(h, b.fires.len()));
                let d = h.dist.as_ref().expect("numbers");
                out.push_str(&format!(" Spread: lowest {:+.1} %, quarter {:+.1} %, quarter from the top {:+.1} %, highest {:+.1} %.", d.min, d.p25, d.p75, d.max));
            }
        }
        if let Some(w) = b.worst_drawdown20 {
            out.push_str(&format!("\nDeepest close below the price of the day it fired within 20 days: {w:+.1} %."));
        }
    }
    for n in b.notes.iter().filter(|n| !n.starts_with("the rule could not")) {
        out.push_str(&format!("\nNote: {n}."));
    }
    out.push_str(&format!("\n{}", backtest::LIMITS.trim_end_matches(" Not advice.")));
    seal(&out, "the daily closes stored from the price source and the rule you wrote")
}

impl Markets {
    /// The `numbers` of the alert of `rule`: the reading, then the past (13.4). The past is the history up to yesterday: today's firing is not a past case.
    pub(crate) fn context_lines(&self, rule: &Rule, reading: &Reading, now: i64) -> Vec<String> {
        let mut lines = vec![reading.text.clone()];
        let Ok((series, _)) = self.live_series(&rule.ticker, now) else { return lines };
        let (closed, _) = clean(&self.store.candles(&rule.ticker, 5000));
        let today = series.last().map(|p| p.day).unwrap_or(0);
        let closed: Vec<_> = closed.into_iter().filter(|p| p.day < today).collect();
        let pos = rule.condition.is_position().then(|| self.position(&rule.ticker)).flatten();
        if pos.is_some() {
            lines.push("As if you held today's position over that history.".into());
        }
        lines.extend(past_lines(&run_with(&closed, 0, rule, pos.as_ref())));
        lines
    }

    /// The owner's rules for the tool: each with its words, state and the reading now. The name is the owner's own and is quoted.
    pub fn rules_text(&self) -> String {
        let rules = self.rules();
        if rules.is_empty() {
            return seal("The owner has written no market rules yet. He does that on the Markets page.", "the rules file");
        }
        let lines: Vec<String> = rules
            .iter()
            .map(|r| {
                let st = self.rule_state(&r.id);
                let fired = if st.last_fired > 0 { format!("last fired {}", super::texts::clock(st.last_fired)) } else { "never fired".into() };
                let now = match self.read_rule(r) {
                    Ok(_) if r.condition == super::rules::Condition::PositionGainMoney => "now: the gain in money is given by the holdings action only".to_string(),
                    Ok(x) => format!("now: {}", x.text),
                    Err(why) => format!("not evaluated: {why}"),
                };
                format!("- {} {}: {}; {}; {fired}; {now}", r.id, quote(&r.name), r.words(), if r.enabled { "on" } else { "off" })
            })
            .collect();
        seal(&format!("The owner's market rules:\n{}", lines.join("\n")), "the rules you wrote and the stored daily history")
    }

    /// The backtest of `rule` on the stored history of its asset. `Err` is the sentence for a history that is not there.
    pub fn backtest_rule(&self, rule: &Rule) -> Result<Backtest, String> {
        let raw = self.store.candles(&rule.ticker, 5000);
        if raw.is_empty() {
            return Err(format!("there is no stored daily history for {} yet; it is read from the price source after market watch is switched on", rule.ticker));
        }
        let pos = rule.condition.is_position().then(|| self.position(&rule.ticker));
        if matches!(pos, Some(None)) {
            return Err(format!("you hold no {}: a backtest of a rule on your position needs one; add it on the Markets page", rule.ticker));
        }
        let (series, skipped) = clean(&raw);
        Ok(run_with(&series, skipped, rule, pos.flatten().as_ref()))
    }
}

#[cfg(test)]
mod tests;
