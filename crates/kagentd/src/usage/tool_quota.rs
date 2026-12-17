//! The words of the `usage` tool for what a quota endpoint said (usage.md section 15.7): when it was asked, the key's own use, what was
//! refused, why an ask failed. Everything here is a number or a fixed sentence of KAgent's: no string of a provider's answer is repeated.

use chrono::{DateTime, Utc};
use serde_json::Value;

/// `just now`, `3 min ago`, `2 h 5 min ago`, `3 days ago`.
pub fn age_text(iso: &str, now: DateTime<Utc>) -> Option<String> {
    let t = DateTime::parse_from_rfc3339(iso).ok()?.with_timezone(&Utc);
    let min = (now - t).num_minutes().max(0);
    Some(match min {
        0 => "just now".into(),
        1..=59 => format!("{min} min ago"),
        60..=1439 => format!("{} h {} min ago", min / 60, min % 60),
        _ => format!("{} days ago", min / 1440),
    })
}

/// Credits or dollars of the answer's own numbers: `420.01`.
fn amount(v: &Value) -> Option<String> {
    v.as_f64().map(|n| format!("{n:.2}"))
}

/// The lines about the quota endpoint of a provider row (none for a row with no `quota`).
pub fn quota_lines(p: &Value, now: DateTime<Utc>) -> Vec<String> {
    let q = &p["quota"];
    if !q.is_object() {
        return Vec::new();
    }
    let who = q["who"].as_str().unwrap_or("the provider");
    let mut out = Vec::new();
    match q["askedAt"].as_str().and_then(|t| age_text(t, now)) {
        Some(age) if q["stale"] == true => out.push(format!("  Asked from {who} {age}: that is old, so it is shown but not used to decide anything.")),
        Some(age) => out.push(format!("  Asked from {who} {age}.")),
        None => out.push(format!("  Not asked from {who} yet.")),
    }
    if q["noLimit"] == true {
        out.push("  No limit on this key.".into());
    }
    let u = &q["usage"];
    if u.is_object() {
        let part = |what: &str, key: &str| amount(&u[key]).map(|a| format!("{what} {a}"));
        let parts: Vec<String> = [part("in all", "total"), part("today", "today"), part("this week", "week"), part("this month", "month")].into_iter().flatten().collect();
        if !parts.is_empty() {
            out.push(format!("  Used on this key (credits, as {who} says): {}.", parts.join(", ")));
        }
    }
    for r in q["refused"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        out.push(format!("  Not shown: {r}."));
    }
    if let Some(e) = q["error"].as_str() {
        let retry = q["backoffSeconds"].as_i64().filter(|s| *s > 0).map(|s| format!(" Next try in {s} s.")).unwrap_or_default();
        out.push(format!("  The last ask failed: {e}.{retry}"));
    }
    out
}
