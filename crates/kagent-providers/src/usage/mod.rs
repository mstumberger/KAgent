//! What a provider says about usage (usage.md section 3): the limit type, its levels, and the seam the daemon plugs into.
//! `headers.rs` reads the rate-limit headers, `errors.rs` the body of a 429.

pub mod errors;
pub mod headers;
pub mod quota;

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kagent_core::model::CallSource;
use kagent_core::protocol::Usage;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Under 70 %.
    Fine,
    /// 70 to 90 % inclusive.
    Close,
    /// Over 90 %.
    NearlyOut,
    /// 100 %, or a 429 that named the limit.
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Unit {
    Requests,
    Tokens,
    /// US dollars: `used` and `total` of the limit are whole cents (usage.md section 15).
    Usd,
    /// Credits of the provider (OpenRouter's key): whole hundredths of a credit (usage.md section 15).
    Credits,
}

/// What a limit applies to, when it is not the whole provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// Only models whose id ends in `:free` (usage.md section 15.3).
    FreeModels,
}

impl Scope {
    /// Whether `model` is in this scope.
    pub fn covers(self, model: &str) -> bool {
        match self {
            Scope::FreeModels => model.trim().to_ascii_lowercase().ends_with(":free"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// A header or the body of an error: the provider said it.
    Provider,
    /// KAgent's own count against a limit the owner typed.
    Kagent,
}

/// One limit of a provider (usage.md section 3). `used` and `total` are `None` for a limit that is known to be out but
/// whose size is not.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub id: String,
    pub name: String,
    pub used: Option<u64>,
    pub total: Option<u64>,
    pub unit: Unit,
    pub resets_at: Option<String>,
    pub source: Source,
    pub level: Level,
    /// Not the whole provider: only these models. Left out of the provider's tightest limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
    /// A fixed word about the reset ("resets weekly"), for a limit with no reset time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When the provider's quota endpoint said it: such a limit goes stale (usage.md section 15.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<String>,
    /// Set when it is shown: asked too long ago to be treated as current. Never `out` for the gate.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
}

/// A limit asked from the endpoint is stale after this long (three asks of 15 minutes).
pub const STALE_AFTER_MIN: i64 = 45;

/// The level of `used` of `total`: under 70 % fine, 70 to 90 % close, over 90 % nearly out, 100 % out. No total: out.
pub fn level_of(used: Option<u64>, total: Option<u64>) -> Level {
    let (Some(used), Some(total)) = (used, total) else { return Level::Out };
    let (u, t) = (used as u128 * 100, total as u128);
    if total == 0 || used >= total {
        Level::Out
    } else if u > t * 90 {
        Level::NearlyOut
    } else if u >= t * 70 {
        Level::Close
    } else {
        Level::Fine
    }
}

impl Limit {
    pub fn new(id: &str, name: &str, used: Option<u64>, total: Option<u64>, unit: Unit, resets_at: Option<DateTime<Utc>>, source: Source) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            used,
            total,
            unit,
            resets_at: resets_at.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            source,
            level: level_of(used, total),
            scope: None,
            note: None,
            asked_at: None,
            stale: false,
        }
    }

    pub fn scoped(mut self, scope: Scope) -> Self {
        self.scope = Some(scope);
        self
    }

    pub fn noted(mut self, note: &str) -> Self {
        self.note = Some(note.to_string());
        self
    }

    /// Said by the quota endpoint at `at`.
    pub fn asked(mut self, at: DateTime<Utc>) -> Self {
        self.asked_at = Some(at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        self
    }

    pub fn asked_time(&self) -> Option<DateTime<Utc>> {
        self.asked_at.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc))
    }

    /// Whether this limit counts for `model` (an unscoped limit counts for all).
    pub fn applies_to(&self, model: &str) -> bool {
        self.scope.is_none_or(|s| s.covers(model))
    }

    /// `stale` at `now`: asked from the endpoint more than `STALE_AFTER_MIN` ago.
    pub fn with_staleness(mut self, now: DateTime<Utc>) -> Self {
        self.stale = self.asked_time().is_some_and(|t| now - t > chrono::Duration::minutes(STALE_AFTER_MIN));
        self
    }

    /// `used / total` as a fraction of 1 (1 for a limit with no total: it is out).
    pub fn fraction(&self) -> f64 {
        match (self.used, self.total) {
            (Some(u), Some(t)) if t > 0 => (u as f64 / t as f64).min(1.0),
            _ => 1.0,
        }
    }

    pub fn resets(&self) -> Option<DateTime<Utc>> {
        self.resets_at.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc))
    }
}

/// The headers of a response that matter here, lower-case names (nothing else is kept: a key never rides along).
pub type Headers = BTreeMap<String, String>;

/// What one response said: its limits (from the headers and, for a 429, the body).
#[derive(Debug, Clone)]
pub struct Observation {
    pub status: u16,
    pub limits: Vec<Limit>,
    pub seen: DateTime<Utc>,
}

/// The seam of the daemon's usage module: the client calls it, it stores. `counted` after a response that ended well,
/// `observed` for every response, success or failure.
pub trait UsageSink: Send + Sync {
    fn counted(&self, provider: &str, model: &str, source: CallSource, usage: &Usage);
    fn observed(&self, provider: &str, observation: Observation);
}

/// The limits one response says: the headers, and for a 429 the body too. Pure, so it is tested on samples.
pub fn limits_of_response(status: u16, headers: &Headers, body: &str, now: DateTime<Utc>) -> Vec<Limit> {
    let mut out = headers::limits_from_headers(headers, now);
    if status == 429 {
        out.extend(errors::limits_from_error(body, headers, now));
    }
    // OpenRouter's 402 and 403 say which limit was hit (usage.md section 15.4).
    out.extend(quota::openrouter::limits_from_error(status, body));
    out
}

/// The headers worth keeping from a response: the rate-limit families and `retry-after`, lower-case. Nothing else.
pub fn pick_headers(all: &reqwest::header::HeaderMap) -> Headers {
    all.iter()
        .filter(|(k, _)| k.as_str().starts_with("anthropic-ratelimit-") || k.as_str().starts_with("x-ratelimit-") || k.as_str() == "retry-after")
        .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_ascii_lowercase(), v.trim().to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_at_their_edges() {
        let at = |used| level_of(Some(used), Some(100));
        assert_eq!(at(0), Level::Fine);
        assert_eq!(at(69), Level::Fine);
        assert_eq!(at(70), Level::Close);
        assert_eq!(at(90), Level::Close);
        assert_eq!(at(91), Level::NearlyOut);
        assert_eq!(at(99), Level::NearlyOut);
        assert_eq!(at(100), Level::Out);
        assert_eq!(at(120), Level::Out);
        assert_eq!(level_of(Some(901), Some(1000)), Level::NearlyOut, "90.1 %");
        assert_eq!(level_of(Some(900), Some(1000)), Level::Close, "exactly 90 %");
        assert_eq!(level_of(None, None), Level::Out);
        assert_eq!(level_of(Some(0), Some(0)), Level::Out, "a limit of nothing is out, not a division by zero");
    }

    #[test]
    fn a_limit_says_its_fraction_and_reset() {
        let now = DateTime::parse_from_rfc3339("2026-11-28T09:00:00Z").unwrap().with_timezone(&Utc);
        let l = Limit::new("requests", "Requests", Some(47), Some(50), Unit::Requests, Some(now), Source::Provider);
        assert_eq!(l.level, Level::NearlyOut);
        assert!((l.fraction() - 0.94).abs() < 1e-9);
        assert_eq!(l.resets(), Some(now));
        assert_eq!(serde_json::to_value(&l).unwrap()["level"], "nearlyOut");
        assert_eq!(Limit::new("rate", "Rate limit", None, None, Unit::Requests, None, Source::Provider).fraction(), 1.0);
    }
}
