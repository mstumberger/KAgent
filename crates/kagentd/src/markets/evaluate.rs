//! Looking at the owner's rules (markets.md section 13.3): on each price pass, for the assets that got a quote; the gate (armed, cooldown); the
//! event of a rule that fired, which goes through the existing alert path. Nothing while the feature is off.

use serde::{Deserialize, Serialize};

use super::measure::{clean, day_num, measure, Pt, Reading};
use super::prices::day_of;
use super::rules::{self, Rule};
use super::store_prices::Stored;
use super::types::{Event, Source, Urgency};
use super::Markets;

/// A live quote older than this (seconds) is not a price now; a delayed one (end of day) may be this old.
const FRESH: i64 = 15 * 60;
const FRESH_DELAYED: i64 = 4 * 86_400;

/// What is kept of a rule between passes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleState {
    /// May fire: the condition was false since it last fired.
    pub armed: bool,
    pub last_fired: i64,
    pub fired: u32,
    pub last_eval: i64,
    /// The last reading's sentence, or why there was none.
    pub note: String,
}

impl Default for RuleState {
    fn default() -> Self {
        Self { armed: true, last_fired: 0, fired: 0, last_eval: 0, note: String::new() }
    }
}

/// One step of the gate. A condition that is true fires when the rule is armed and its cooldown is over; a false one arms it; no reading changes nothing.
pub fn step(state: &mut RuleState, reading: &Result<Reading, String>, now: i64, cooldown_secs: i64) -> bool {
    state.last_eval = now;
    match reading {
        Err(why) => {
            state.note = format!("not evaluated: {why}");
            false
        }
        Ok(r) => {
            state.note = r.text.clone();
            if !r.fired {
                state.armed = true;
                return false;
            }
            if state.armed && (state.last_fired == 0 || now - state.last_fired >= cooldown_secs) {
                state.armed = false;
                state.last_fired = now;
                state.fired += 1;
                return true;
            }
            false
        }
    }
}

impl Markets {
    pub fn rule_state(&self, id: &str) -> RuleState {
        self.store.meta(&format!("rule:{id}")).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
    }

    pub(crate) fn save_rule_state(&self, id: &str, s: &RuleState) {
        if let Ok(v) = serde_json::to_string(s) {
            let _ = self.store.set_meta(&format!("rule:{id}"), &v);
        }
    }

    pub fn rules(&self) -> Vec<Rule> {
        rules::load(&self.config_dir).rules
    }

    /// The series of a rule's asset as the live reading sees it: the closed candles before the quote's day, then the live price for that day.
    /// `Err` says why there is no live price.
    pub fn live_series(&self, ticker: &str, now: i64) -> Result<(Vec<Pt>, Stored), String> {
        let q = self.store.last_quote(ticker).ok_or("no quote yet")?;
        let age = now - q.ts;
        if age > if q.delayed { FRESH_DELAYED } else { FRESH } {
            return Err(format!("the last quote is {} old", if age >= 86_400 { format!("{} days", age / 86_400) } else { format!("{} minutes", age / 60) }));
        }
        if !q.price.is_finite() || q.price <= 0.0 {
            return Err("the last quote is not a usable price".into());
        }
        let today = day_num(&day_of(q.ts)).ok_or("the quote has no day")?;
        let (mut series, _) = clean(&self.store.candles(ticker, 5000));
        series.retain(|p| p.day < today);
        series.push(Pt { day: today, close: q.price, volume: None });
        Ok((series, q))
    }

    /// The reading of a rule now, without touching its state.
    pub fn read_rule(&self, rule: &Rule) -> Result<Reading, String> {
        let (series, _) = self.live_series(&rule.ticker, self.clock.now())?;
        measure(&series, rule)
    }

    /// One look at the enabled rules of `tickers` (those that got a quote in this pass). Returns the events raised.
    pub fn evaluate_rules(&self, tickers: &[String]) -> Vec<String> {
        if !self.config().enabled {
            return Vec::new();
        }
        let now = self.clock.now();
        let mut raised = Vec::new();
        for rule in self.rules().into_iter().filter(|r| r.enabled && tickers.contains(&r.ticker)) {
            let mut st = self.rule_state(&rule.id);
            let reading = self.read_rule(&rule);
            let fire = step(&mut st, &reading, now, i64::from(rule.cooldown_hours) * 3600);
            self.save_rule_state(&rule.id, &st);
            if let (true, Ok(r)) = (fire, &reading) {
                if let Some(id) = self.raise_rule(&rule, r, now) {
                    raised.push(id);
                }
            }
        }
        raised
    }

    /// The event of a rule that fired. Its urgency is `now` by code: the owner wrote the rule (the table of section 7 rates news).
    fn raise_rule(&self, rule: &Rule, reading: &Reading, now: i64) -> Option<String> {
        let id = format!("rl_{}_{now}", rule.id);
        let source = self.store.last_quote(&rule.ticker).map(|q| q.source).unwrap_or_default();
        let e = Event {
            id: id.clone(),
            title: format!("{}: {}", rule.ticker, rule.name.trim()),
            first_ts: now,
            last_ts: now,
            sources: vec![Source { feed: format!("rule:{}", rule.id), feed_name: "Your rule".into(), link: String::new(), title: rule.name.trim().into(), ts: now }],
            assets: vec![rule.ticker.clone()],
            tags: vec![],
            classes: vec![],
            types: vec![],
            opinion: None,
            urgency: Urgency::Now,
            rule: "owner-rule".into(),
            why: format!("your rule fired: {}", rule.words()),
            numbers: self.context_lines(rule, reading, &source, now),
            kind: "rule".into(),
            alerted: None,
            held: false,
            told: vec![],
        };
        self.store.save_event(&e).ok()?;
        Some(id)
    }

    /// The numbers of an alert (13.4). Filled in by `context.rs`.
    fn context_lines(&self, _rule: &Rule, reading: &Reading, _source: &str, _now: i64) -> Vec<String> {
        vec![reading.text.clone()]
    }
}

#[cfg(test)]
mod tests;
