//! OpenRouter's `GET /api/v1/key` as limits, and the `limit_source` of its 402 and 403 bodies (usage.md sections 15.3 and 15.4).
//!
//! Built only from what OpenRouter's limits page says (read 2026-12-04). The answer is untrusted: every number is checked, a field that
//! is not right is refused with a sentence and never shown, and no string of the answer is kept (`label` is not read).

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

use super::{KeyUsage, Quota};
use crate::usage::{Limit, Scope, Source, Unit};

/// The ids of the limits an answer of this endpoint owns (replaced as a set).
pub const OWNED: &[&str] = &["credit", "free-requests", "budget"];

const MAX_MONEY: f64 = 1e12;
const MAX_COUNT: f64 = 1e9;

/// A number of the answer that is allowed: finite, not negative, at most `max`. `None` for null or absent (silently) and for a number
/// that is not allowed (with its sentence in `refused`).
fn number(v: Option<&Value>, name: &str, max: f64, refused: &mut Vec<String>) -> Option<f64> {
    match v? {
        Value::Null => None,
        Value::Number(n) => match n.as_f64() {
            Some(x) if !x.is_finite() => refuse(refused, name, "is not a finite number"),
            Some(x) if x < 0.0 => refuse(refused, name, "is negative"),
            Some(x) if x > max => refuse(refused, name, "is out of range"),
            Some(x) => Some(x),
            None => refuse(refused, name, "is not a number"),
        },
        _ => refuse(refused, name, "is not a number"),
    }
}

fn refuse(refused: &mut Vec<String>, name: &str, why: &str) -> Option<f64> {
    refused.push(format!("`{name}` {why}: not shown"));
    None
}

/// A whole count (an integer) of the answer, with the same checks.
fn count(v: Option<&Value>, name: &str, refused: &mut Vec<String>) -> Option<u64> {
    let x = number(v, name, MAX_COUNT, refused)?;
    if x.fract() != 0.0 {
        refuse(refused, name, "is not a whole number");
        return None;
    }
    Some(x as u64)
}

/// Whole hundredths of a credit or a dollar.
fn hundredths(x: f64) -> u64 {
    (x * 100.0).round() as u64
}

fn reset_word(v: Option<&Value>) -> Option<&'static str> {
    match v?.as_str()? {
        "daily" => Some("resets daily"),
        "weekly" => Some("resets weekly"),
        "monthly" => Some("resets monthly"),
        _ => None,
    }
}

fn next_utc_midnight(now: DateTime<Utc>) -> DateTime<Utc> {
    let day = now.date_naive().succ_opt().unwrap_or(now.date_naive());
    Utc.from_utc_datetime(&day.and_hms_opt(0, 0, 0).unwrap_or_default())
}

pub fn map(answer: &Value, now: DateTime<Utc>) -> Result<Quota, String> {
    let data = answer.get("data").filter(|d| d.is_object()).ok_or_else(|| "the answer of OpenRouter has no data".to_string())?;
    let mut q = Quota::default();
    credit(data, now, &mut q);
    free_requests(data, now, &mut q);
    budget(data, now, &mut q);
    let mut sink = Vec::new();
    let mut num = |key: &str| number(data.get(key), key, MAX_MONEY, &mut sink);
    let usage = KeyUsage { total: num("usage"), today: num("usage_daily"), week: num("usage_weekly"), month: num("usage_monthly"), byok: num("byok_usage") };
    q.refused.extend(sink);
    if usage != KeyUsage::default() {
        q.usage = Some(usage);
    }
    Ok(q)
}

/// The key's own cap: `limit` and `limit_remaining`; null is "no limit on this key", never a limit.
fn credit(data: &Value, now: DateTime<Utc>, q: &mut Quota) {
    let Some(raw) = data.get("limit") else { return };
    if raw.is_null() {
        q.no_limit = data.get("limit_remaining").is_none_or(Value::is_null);
        return;
    }
    let Some(total) = number(Some(raw), "limit", MAX_MONEY, &mut q.refused) else { return };
    let Some(left) = number(data.get("limit_remaining"), "limit_remaining", MAX_MONEY, &mut q.refused) else {
        if data.get("limit_remaining").is_none_or(Value::is_null) {
            q.refused.push("`limit_remaining` is missing: the credit left is not guessed".into());
        }
        return;
    };
    if left > total {
        q.refused.push("`limit_remaining` is above `limit`: not shown".into());
        return;
    }
    let (total, left) = (hundredths(total), hundredths(left));
    let mut limit = Limit::new("credit", "Credit on this key", Some(total - left.min(total)), Some(total), Unit::Credits, None, Source::Provider).asked(now);
    if let Some(word) = reset_word(data.get("limit_reset")) {
        limit = limit.noted(word);
    }
    q.limits.push(limit);
}

/// `free_model_daily_requests`: for models whose id ends in `:free` only; the day is the UTC day.
fn free_requests(data: &Value, now: DateTime<Utc>, q: &mut Quota) {
    let Some(f) = data.get("free_model_daily_requests").filter(|f| f.is_object()) else { return };
    let (Some(used), Some(total)) = (count(f.get("used"), "free_model_daily_requests.used", &mut q.refused), count(f.get("limit"), "free_model_daily_requests.limit", &mut q.refused)) else { return };
    // `remaining` may be absent: it is computed, and never negative. When it is given and tighter, it wins.
    let given = count(f.get("remaining"), "free_model_daily_requests.remaining", &mut q.refused);
    let left = total.saturating_sub(used).min(given.unwrap_or(u64::MAX));
    let limit = Limit::new("free-requests", "Free-model requests today", Some(total - left), Some(total), Unit::Requests, Some(next_utc_midnight(now)), Source::Provider).scoped(Scope::FreeModels).asked(now);
    q.limits.push(limit);
}

/// `effective_budget` (USD): its `limit_usd`, what is spent and what is left.
fn budget(data: &Value, now: DateTime<Utc>, q: &mut Quota) {
    let Some(b) = data.get("effective_budget").filter(|b| b.is_object()) else { return };
    let Some(total) = number(b.get("limit_usd"), "effective_budget.limit_usd", MAX_MONEY, &mut q.refused) else { return };
    let spent = number(b.get("spend_usd"), "effective_budget.spend_usd", MAX_MONEY, &mut q.refused);
    let given = number(b.get("remaining_usd"), "effective_budget.remaining_usd", MAX_MONEY, &mut q.refused);
    let Some(left) = [spent.map(|s| (total - s).max(0.0)), given].into_iter().flatten().reduce(f64::min) else {
        q.refused.push("`effective_budget` has neither `spend_usd` nor `remaining_usd`: not shown".into());
        return;
    };
    let reset = match b.get("resets_at") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => match DateTime::parse_from_rfc3339(s) {
            Ok(t) => Some(t.with_timezone(&Utc)),
            Err(_) => {
                q.refused.push("`effective_budget.resets_at` is not a time: not shown".into());
                None
            }
        },
        Some(_) => {
            q.refused.push("`effective_budget.resets_at` is not a time: not shown".into());
            None
        }
    };
    let (total, left) = (hundredths(total), hundredths(left));
    q.limits.push(Limit::new("budget", "Budget", Some(total - left.min(total)), Some(total), Unit::Usd, reset, Source::Provider).asked(now));
}

/// What a 402 or 403 body says about which limit was hit (`error.metadata.limit_source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitSource {
    pub id: &'static str,
    pub name: &'static str,
    pub unit: Unit,
    /// A sentence for the owner and the fallback; it holds "out of credit" or "quota" so the loop classes it as a quota error.
    pub sentence: &'static str,
}

pub fn limit_source(status: u16, body: &str) -> Option<LimitSource> {
    if !matches!(status, 402 | 403) {
        return None;
    }
    let json: Value = serde_json::from_str(body.trim()).ok()?;
    let name = json.get("error")?.get("metadata")?.get("limit_source")?.as_str()?;
    Some(match name {
        "openrouter_key_limit" => LimitSource { id: "credit", name: "Credit on this key", unit: Unit::Credits, sentence: "OpenRouter: out of credit on this key, its spending limit is used up (raise it on openrouter.ai/keys)" },
        "openrouter_credits" => LimitSource { id: "account-credits", name: "Account credits", unit: Unit::Credits, sentence: "OpenRouter: the credits of the account are used up (out of credit; add credits)" },
        "openrouter_in_flight_budget" => LimitSource { id: "in-flight", name: "Budget of running requests", unit: Unit::Credits, sentence: "OpenRouter: requests that are still running use the whole budget; wait for them (out of quota for now)" },
        "openrouter_guardrail_budget" => LimitSource { id: "guardrail", name: "Guardrail budget", unit: Unit::Usd, sentence: "OpenRouter: a guardrail budget is spent (out of quota)" },
        "openrouter_workspace_budget" => LimitSource { id: "workspace", name: "Workspace budget", unit: Unit::Usd, sentence: "OpenRouter: the budget of the workspace is spent (out of quota)" },
        _ => return None,
    })
}

/// The limit a 402 or 403 body names: out, with no size and no reset.
pub fn limits_from_error(status: u16, body: &str) -> Vec<Limit> {
    limit_source(status, body).map(|s| Limit::new(s.id, s.name, None, None, s.unit, None, Source::Provider)).into_iter().collect()
}

