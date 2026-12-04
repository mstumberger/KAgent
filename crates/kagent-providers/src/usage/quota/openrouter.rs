//! OpenRouter's `GET /api/v1/key` as limits (usage.md section 15.3).

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::Quota;
use crate::usage::{Limit, Source, Unit};

/// The ids of the limits this answer owns.
pub const OWNED: &[&str] = &["credit"];

fn cents(v: &Value) -> Option<u64> {
    let dollars = v.as_f64().filter(|d| d.is_finite() && *d >= 0.0)?;
    Some((dollars * 100.0).round() as u64)
}

pub fn map(answer: &Value, now: DateTime<Utc>) -> Result<Quota, String> {
    let data = answer.get("data").filter(|d| d.is_object()).ok_or_else(|| "the answer of OpenRouter has no data".to_string())?;
    let mut quota = Quota::default();
    let (limit, left) = (data.get("limit").and_then(cents), data.get("limit_remaining").and_then(cents));
    match (limit, left) {
        (Some(total), Some(left)) if total > 0 && left <= total => quota.limits.push(Limit::new("credit", "Credit", Some(total - left), Some(total), Unit::Usd, None, Source::Provider).asked(now)),
        _ => quota.no_limit = data.get("limit").is_some_and(Value::is_null),
    }
    Ok(quota)
}
