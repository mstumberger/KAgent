//! Urgency from rules, not from a model's mood (markets.md section 7). Pure: the facts are counted by code and a table that the owner can
//! edit decides. The first rule that matches wins. A model's opinion is never an input of its own: its type counts only through the
//! table's conditions (two sources, the watchlist, a fresh event).

use serde::{Deserialize, Serialize};

use super::types::{is_severe, Urgency};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UrgencyRule {
    pub id: String,
    pub urgency: Urgency,
    /// The event has one of these types (empty: any).
    #[serde(default)]
    pub types: Vec<String>,
    /// At least this many distinct feeds.
    #[serde(default)]
    pub min_sources: u32,
    /// Touches the watchlist or the whole market.
    #[serde(default)]
    pub touches: bool,
    /// Only a price event (a threshold crossed on a watched asset).
    #[serde(default)]
    pub price: bool,
    /// Not a follow-up of something already told.
    #[serde(default)]
    pub new_only: bool,
    /// The event's first report is at most this old (minutes); none: no limit.
    #[serde(default)]
    pub max_age_min: Option<u32>,
    #[serde(default)]
    pub note: String,
}

fn rule(id: &str, urgency: Urgency, note: &str) -> UrgencyRule {
    UrgencyRule { id: id.into(), urgency, types: Vec::new(), min_sources: 0, touches: false, price: false, new_only: false, max_age_min: None, note: note.into() }
}

/// The shipped table (markets.md section 7).
pub fn default_rules() -> Vec<UrgencyRule> {
    let noise: Vec<String> = ["opinion", "prediction", "sponsored"].iter().map(|s| s.to_string()).collect();
    let severe: Vec<String> = ["exchange_failure", "hack", "emergency_rate", "trading_halt", "bankruptcy"].iter().map(|s| s.to_string()).collect();
    vec![
        UrgencyRule { types: noise, ..rule("noise", Urgency::Drop, "an opinion piece, a price prediction or sponsored content") },
        UrgencyRule { types: severe.clone(), min_sources: 2, touches: true, max_age_min: Some(180), ..rule("severe", Urgency::Now, "a severe type of event, reported by two or more sources, on your watchlist or the whole market") },
        UrgencyRule { price: true, touches: true, max_age_min: Some(60), ..rule("price-threshold", Urgency::Now, "a price moved beyond your threshold on a watched asset") },
        UrgencyRule { types: severe, touches: true, ..rule("severe-single", Urgency::Soon, "a severe type with one source so far; it waits for a second") },
        UrgencyRule { touches: true, new_only: true, ..rule("relevant", Urgency::Soon, "new and relevant to your watchlist, not severe") },
        rule("other", Urgency::Digest, "everything else goes to the summaries"),
    ]
}

/// What the table needs to know of an event; all of it counted by code.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Types of the event (code's, plus the model's).
    pub kinds: Vec<String>,
    pub sources: u32,
    pub touches: bool,
    pub market_wide: bool,
    pub price: bool,
    pub follow_up: bool,
    /// Minutes since the first report.
    pub age_min: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub urgency: Urgency,
    pub rule: String,
    pub why: String,
}

fn matches(r: &UrgencyRule, f: &Facts) -> bool {
    (r.types.is_empty() || f.kinds.iter().any(|k| r.types.contains(k)))
        && f.sources >= r.min_sources
        && (!r.touches || f.touches || f.market_wide)
        && (!r.price || f.price)
        && (!r.new_only || !f.follow_up)
        && r.max_age_min.is_none_or(|max| f.age_min <= max)
        // A price event is never a news row, and a news row never a price event.
        && (r.price || !f.price || r.urgency != Urgency::Now)
}

pub fn decide(rules: &[UrgencyRule], f: &Facts) -> Decision {
    for r in rules {
        if matches(r, f) {
            let why = format!("rule \"{}\": {} ({} source{})", r.id, r.note, f.sources, if f.sources == 1 { "" } else { "s" });
            return Decision { urgency: r.urgency, rule: r.id.clone(), why };
        }
    }
    Decision { urgency: Urgency::Digest, rule: "default".into(), why: "no rule matched: summaries".into() }
}

/// The table as the owner may save it: a `now` row needs a real condition (markets.md section 7).
pub fn validate(rules: &[UrgencyRule]) -> Result<(), String> {
    if rules.len() > 30 {
        return Err("at most 30 urgency rules".into());
    }
    let mut seen = std::collections::HashSet::new();
    for r in rules {
        if r.id.trim().is_empty() || r.id.len() > 40 || !seen.insert(r.id.clone()) {
            return Err(format!("rule id \"{}\" is empty, too long or repeated", r.id));
        }
        if !super::guard::forbidden(&r.note).is_empty() {
            return Err(format!("rule \"{}\": the note uses a word KAgent does not use (will, should buy, should sell, safe, guaranteed)", r.id));
        }
        if r.note.len() > 200 || r.types.len() > 20 {
            return Err(format!("rule \"{}\": a note is at most 200 characters and 20 types", r.id));
        }
        if let Some(bad) = r.types.iter().find(|t| !super::types::all_types().contains(&t.as_str())) {
            return Err(format!("rule \"{}\": \"{bad}\" is not an event type", r.id));
        }
        if r.urgency == Urgency::Now {
            let by_price = r.price;
            let by_severity = !r.types.is_empty() && r.types.iter().all(|t| is_severe(t)) && r.min_sources >= 2;
            if !by_price && !by_severity {
                return Err(format!("rule \"{}\": a \"now\" rule needs a price condition, or severe types and at least 2 sources (a model's opinion alone never makes \"now\")", r.id));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
