//! Matching an event to the watchlist and to macro tags, and the types code can read from a headline (markets.md sections 4 and 6). Pure.

use std::collections::HashMap;

use super::types::{Asset, AssetClass};

/// What a text names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Matched {
    /// Tickers of the watchlist.
    pub assets: Vec<String>,
    /// Macro tags.
    pub tags: Vec<String>,
    /// Classes of the watchlist that a tag touches.
    pub classes: Vec<AssetClass>,
}

impl Matched {
    pub fn touches(&self) -> bool {
        !self.assets.is_empty() || !self.classes.is_empty()
    }

    /// A tag that moves a whole class: rates, inflation, war, sanctions.
    pub fn market_wide(&self) -> bool {
        !self.classes.is_empty() && self.tags.iter().any(|t| matches!(t.as_str(), "rates" | "inflation" | "war" | "sanctions"))
    }
}

/// The tags and the phrases that name them (lower case, matched on word starts).
const TAGS: [(&str, &[&str]); 7] = [
    ("rates", &["interest rate", "rate hike", "rate cut", "fomc", "basis points", "federal funds", "policy rate", "rate decision", "fed holds", "fed raises", "fed cuts"]),
    ("inflation", &["inflation", "consumer price", "cpi", "producer price", "price index"]),
    ("regulation", &["regulat", "sec charge", "sec sue", "crackdown", "legislation", "etf approv", "etf reject", "licen"]),
    ("exchange_failure", &["halts withdrawal", "halted withdrawal", "suspends withdrawal", "suspended withdrawal", "withdrawals halted", "withdrawals paused", "withdrawals suspended", "insolven", "exchange collapse", "trading halted", "halts trading"]),
    ("hack", &["hack", "exploit", "stolen", "breach", "drained"]),
    ("war", &["war ", "war,", "war.", "invasion", "missile", "military strike", "armed conflict"]),
    ("sanctions", &["sanction"]),
];

fn tag_classes(tag: &str) -> &'static [AssetClass] {
    match tag {
        "regulation" | "exchange_failure" | "hack" => &[AssetClass::Crypto],
        _ => &[AssetClass::Crypto, AssetClass::Stock],
    }
}

/// `needle` in `hay` (both lower case) with no letter or digit on either side.
pub fn contains_word(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(at) = hay[from..].find(needle) {
        let start = from + at;
        let end = start + needle.len();
        let before = hay[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = hay[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return true;
        }
        from = start + hay[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// `ticker` named in `text`: as it is written (3 characters or more) or after a `$` in any case, so `AI`, `ON` or `IT` in a sentence is no asset.
pub fn ticker_named(text: &str, ticker: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '$' || c == '.' || c == '-')).any(|w| {
        let w = w.trim_matches(|c| c == '.' || c == '-');
        match w.strip_prefix('$') {
            Some(rest) => rest.eq_ignore_ascii_case(ticker),
            None => w == ticker && ticker.len() >= 3,
        }
    })
}

/// The assets and tags a text names. `table` holds the shipped names of common tickers; the owner's own names and aliases come first.
pub fn match_text(text: &str, assets: &[Asset], table: &HashMap<String, Vec<String>>) -> Matched {
    let lower = format!("{} ", text.to_lowercase());
    let mut out = Matched::default();
    for a in assets {
        let names = std::iter::once(a.name.clone()).chain(a.aliases.iter().cloned()).chain(table.get(&a.ticker).cloned().unwrap_or_default());
        let named = names.map(|n| n.trim().to_lowercase()).filter(|n| n.chars().count() >= 3).any(|n| contains_word(&lower, &n));
        if (ticker_named(text, &a.ticker) || named) && !out.assets.contains(&a.ticker) {
            out.assets.push(a.ticker.clone());
        }
    }
    for (tag, phrases) in TAGS {
        if phrases.iter().any(|p| lower.contains(p) && (p.chars().next().is_some_and(|c| !c.is_alphanumeric()) || starts_word(&lower, p))) {
            out.tags.push(tag.to_string());
            for class in tag_classes(tag) {
                if assets.iter().any(|a| a.class == *class) && !out.classes.contains(class) {
                    out.classes.push(*class);
                }
            }
        }
    }
    out
}

/// `phrase` occurs in `hay` at the start of a word.
fn starts_word(hay: &str, phrase: &str) -> bool {
    hay.match_indices(phrase).any(|(i, _)| hay[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
}

/// The types of event that a headline's own words show: severe ones, the noise ones, and the plain ones. Code only; a model may add to it.
pub fn type_hints(text: &str) -> Vec<String> {
    let lower = format!(" {} ", text.to_lowercase());
    let any = |phrases: &[&str]| phrases.iter().any(|p| starts_word(&lower, p));
    let mut out: Vec<&str> = Vec::new();
    if any(&["halts withdrawal", "halted withdrawal", "suspends withdrawal", "suspended withdrawal", "withdrawals halted", "withdrawals paused", "withdrawals suspended", "exchange collapse", "exchange insolven"]) {
        out.push("exchange_failure");
    }
    if any(&["hack", "exploit", "drained", "stolen", "breach"]) {
        out.push("hack");
    }
    if any(&["emergency rate", "emergency cut", "emergency hike", "unscheduled rate", "emergency meeting"]) {
        out.push("emergency_rate");
    }
    if any(&["trading halt", "trading halted", "halts trading", "circuit breaker"]) {
        out.push("trading_halt");
    }
    if any(&["bankruptcy", "chapter 11", "files for insolvency", "insolvent"]) {
        out.push("bankruptcy");
    }
    if any(&["interest rate", "rate hike", "rate cut", "fomc", "basis points", "rate decision"]) {
        out.push("rates");
    }
    if any(&["inflation", "consumer price", "cpi"]) {
        out.push("inflation");
    }
    if any(&["regulat", "sec charge", "sec sue", "crackdown", "legislation"]) {
        out.push("regulation");
    }
    if any(&["earnings", "quarterly results", "revenue"]) {
        out.push("earnings");
    }
    if any(&["war ", "war,", "war.", "invasion", "missile"]) {
        out.push("war");
    }
    if any(&["sanction"]) {
        out.push("sanctions");
    }
    if any(&["opinion:", "opinion |", "analysis:", "op-ed", "editorial", "why you should", "my take", "should you buy", "is it time to buy"]) {
        out.push("opinion");
    }
    if any(&["price prediction", "prediction:", "predicts", "forecast", "could reach", "could hit", "set to hit", "to hit $", "price target", "could soar", "could surge", "could crash"]) {
        out.push("prediction");
    }
    if any(&["sponsored", "partner content", "advertorial", "paid post", "promoted post"]) {
        out.push("sponsored");
    }
    out.into_iter().map(String::from).collect()
}

#[cfg(test)]
mod tests;
