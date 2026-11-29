//! Prices behind a trait (markets.md section 5): a source answers quotes and daily candles for the assets of its class, and has a budget
//! that the poller keeps. The adapters are `kraken.rs` (crypto, no key) and `alphavantage.rs` (stocks, the owner's key).

use std::collections::VecDeque;

use async_trait::async_trait;

use super::types::{Asset, AssetClass};

#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub ticker: String,
    pub price: f64,
    /// Unix seconds: when the price was true, as far as the source says.
    pub ts: i64,
    pub source: String,
    /// The source says its quotes are late (end of day, or 15 minutes).
    pub delayed: bool,
    /// The previous close, when the source gives it.
    pub prev_close: Option<f64>,
    /// Today's open, when the source gives it.
    pub open: Option<f64>,
    /// "close of 2026-11-27", for a delayed quote.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candle {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// The source's rate limit or daily allowance said no.
    Limit(String),
    /// The source does not know this asset.
    Unknown(String),
    /// A failure to reach it or to read the answer.
    Down(String),
    /// No key yet.
    NoKey,
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Limit(s) | Self::Unknown(s) | Self::Down(s) => f.write_str(s),
            Self::NoKey => f.write_str("no key is set"),
        }
    }
}

/// What a source allows: requests a minute, and a day's allowance when it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub per_min: u32,
    pub per_day: Option<u32>,
}

#[async_trait]
pub trait PriceSource: Send + Sync {
    fn name(&self) -> &'static str;
    fn class(&self) -> AssetClass;
    fn budget(&self) -> Budget;
    /// Seconds between two polls of the quotes.
    fn interval(&self) -> i64;
    /// Quotes are late (labelled "delayed").
    fn delayed(&self) -> bool;
    /// The quotes of many assets come in one request (else one request an asset).
    fn batch(&self) -> bool;
    /// False until what the source needs (a key) is there.
    async fn ready(&self) -> bool;
    async fn quotes(&self, assets: &[Asset], now: i64) -> Result<Vec<Quote>, SourceError>;
    async fn daily(&self, asset: &Asset) -> Result<Vec<Candle>, SourceError>;
}

/// The calls made, to keep a source inside its budget. Pure; the poller owns one per source.
#[derive(Debug, Clone, Default)]
pub struct Ledger {
    calls: VecDeque<i64>,
    day: String,
    today: u32,
}

impl Ledger {
    pub fn with_day(day: &str, count: u32) -> Self {
        Self { calls: VecDeque::new(), day: day.into(), today: count }
    }

    /// Whether a call may be made at `now` (`day` is the UTC date): none, or how many seconds to wait. A spent day's allowance waits for the next day.
    pub fn permit(&mut self, budget: Budget, now: i64, day: &str) -> Result<(), i64> {
        if self.day != day {
            self.day = day.into();
            self.today = 0;
        }
        while self.calls.front().is_some_and(|t| now - t >= 60) {
            self.calls.pop_front();
        }
        if budget.per_day.is_some_and(|d| self.today >= d) {
            return Err(3600);
        }
        if self.calls.len() as u32 >= budget.per_min {
            return Err(60 - (now - self.calls.front().copied().unwrap_or(now)).min(59));
        }
        Ok(())
    }

    pub fn record(&mut self, now: i64) {
        self.calls.push_back(now);
        self.today += 1;
    }

    pub fn used_today(&self) -> (String, u32) {
        (self.day.clone(), self.today)
    }
}

/// Seconds to leave a source alone after its `failures`th failure in a row: 1, 2, 4 ... minutes, at most 30.
pub fn backoff(failures: u32) -> i64 {
    (60 * 2i64.saturating_pow(failures.saturating_sub(1).min(10))).min(1800)
}

pub fn day_of(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// The reading of a number the sources send as text.
pub fn num(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().trim_end_matches('%').parse().ok())).filter(|n| n.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ledger_keeps_a_per_minute_and_a_per_day_budget() {
        let b = Budget { per_min: 2, per_day: Some(3) };
        let mut l = Ledger::default();
        assert_eq!(l.permit(b, 1000, "d1"), Ok(()));
        l.record(1000);
        l.record(1010);
        assert_eq!(l.permit(b, 1020, "d1"), Err(40), "the third call of a minute waits for the first to age");
        assert_eq!(l.permit(b, 1061, "d1"), Ok(()));
        l.record(1061);
        assert!(l.permit(b, 1200, "d1").is_err(), "a spent day's allowance");
        assert_eq!(l.permit(b, 90_000, "d2"), Ok(()), "the next day starts again");
        assert_eq!(Ledger::with_day("d1", 3).permit(b, 5000, "d1"), Err(3600));
    }

    #[test]
    fn the_backoff_doubles_to_half_an_hour() {
        assert_eq!((1..=7).map(backoff).collect::<Vec<_>>(), [60, 120, 240, 480, 960, 1800, 1800]);
        assert_eq!(day_of(1_795_824_000), "2026-11-28");
        assert_eq!((num(&serde_json::json!("1.5")), num(&serde_json::json!("2.9237%")), num(&serde_json::json!("x"))), (Some(1.5), Some(2.9237), None));
    }
}
