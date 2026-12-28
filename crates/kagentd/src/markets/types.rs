//! The words of market watch (markets.md): assets, events, urgency. Plain data, no behaviour beyond names.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum AssetClass {
    Crypto,
    Stock,
}

impl AssetClass {
    pub fn name(self) -> &'static str {
        match self {
            Self::Crypto => "crypto",
            Self::Stock => "stock",
        }
    }
}

/// One line of the watchlist (`<config>/markets.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asset {
    pub ticker: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub class: AssetClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Drop,
    Digest,
    Soon,
    Now,
}

impl Urgency {
    pub fn name(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::Digest => "digest",
            Self::Soon => "soon",
            Self::Now => "now",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "drop" => Some(Self::Drop),
            "digest" => Some(Self::Digest),
            "soon" => Some(Self::Soon),
            "now" => Some(Self::Now),
            _ => None,
        }
    }
}

/// The types of an event (markets.md section 6).
pub const SEVERE_TYPES: [&str; 5] = ["exchange_failure", "hack", "emergency_rate", "trading_halt", "bankruptcy"];
pub const NOISE_TYPES: [&str; 3] = ["opinion", "prediction", "sponsored"];
pub const OTHER_TYPES: [&str; 7] = ["rates", "inflation", "regulation", "earnings", "war", "sanctions", "other"];

pub fn all_types() -> Vec<&'static str> {
    SEVERE_TYPES.iter().chain(NOISE_TYPES.iter()).chain(OTHER_TYPES.iter()).copied().collect()
}

pub fn is_severe(kind: &str) -> bool {
    SEVERE_TYPES.contains(&kind)
}

/// One report of an event: a feed's item, or the price source for a price event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub feed: String,
    pub feed_name: String,
    pub link: String,
    pub title: String,
    /// Unix seconds.
    pub ts: i64,
}

/// What a model said, read into enumerated fields (markets.md section 6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Opinion {
    pub event_type: String,
    pub assets: Vec<String>,
    pub direction: String,
    pub scope: String,
    pub novelty: String,
    pub confidence: f64,
    /// `local`, `cloud` or `decision`.
    pub by: String,
}

/// The story: one or more sources about the same thing, with what was matched and why it got its urgency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub title: String,
    pub first_ts: i64,
    pub last_ts: i64,
    pub sources: Vec<Source>,
    /// Tickers of the watchlist the event names.
    pub assets: Vec<String>,
    /// Macro tags: rates, inflation, regulation, exchange_failure, hack, war, sanctions.
    pub tags: Vec<String>,
    /// The classes the matched tags touch that the watchlist holds.
    pub classes: Vec<AssetClass>,
    /// The types code found (`type_hints`).
    pub types: Vec<String>,
    pub opinion: Option<Opinion>,
    pub urgency: Urgency,
    /// The rule that gave the urgency, and its note.
    pub rule: String,
    pub why: String,
    /// Numbers that are evidence: the tape, a threshold.
    pub numbers: Vec<String>,
    /// `price` for a threshold event, else `news`.
    pub kind: String,
    /// When a `now` alert went out (unix seconds), or was held by the quiet hours.
    pub alerted: Option<i64>,
    pub held: bool,
    pub told: Vec<String>,
}

impl Event {
    /// Distinct feeds that reported it.
    pub fn source_count(&self) -> usize {
        let mut feeds: Vec<&str> = self.sources.iter().map(|s| s.feed.as_str()).collect();
        feeds.sort_unstable();
        feeds.dedup();
        feeds.len()
    }

    /// The type that decides severity: a severe one code found, else the model's.
    pub fn kinds(&self) -> Vec<String> {
        let mut kinds = self.types.clone();
        if let Some(o) = &self.opinion {
            if !o.event_type.is_empty() && !kinds.contains(&o.event_type) {
                kinds.push(o.event_type.clone());
            }
        }
        kinds
    }
}
