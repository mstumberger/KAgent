//! A worker that ended on a usage limit (workflows.md section 13.1): what it said and when the limit resets. One notion: a coder's
//! own "usage limit reached" result, and the route book's `out` state (routes.md section 6) for a subagent. Nothing here asks a model.

use chrono::{DateTime, Duration, Local, NaiveTime, TimeZone, Utc};
use regex::Regex;
use std::sync::OnceLock;

use crate::agent::children::{cut, End};
use crate::agent::notice::ErrorClass;

/// The prefix the coder runner puts on a limit (`coders/feed.rs`).
pub const CODER_PREFIX: &str = "usage limit reached: ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitHit {
    pub until: Option<DateTime<Utc>>,
    pub said: String,
}

/// The limit a failed coder run reports, with the reset read from its words.
pub fn from_coder_error(error: &str, now: DateTime<Utc>) -> Option<LimitHit> {
    let said = error.trim().strip_prefix(CODER_PREFIX)?;
    Some(LimitHit { until: reset_time(said, now), said: cut(said.trim(), 300).replace('\n', " ") })
}

/// A subagent's failed end that is a limit: the route book says so (with the reset), or the error is a quota error and nothing says when.
pub fn from_subagent(end: &End, seen: Option<crate::agent::routes::LimitSeen>) -> Option<LimitHit> {
    if let Some(s) = seen {
        return Some(LimitHit { until: s.until, said: cut(s.said.trim(), 300).replace('\n', " ") });
    }
    let error = end.error.as_deref()?;
    (ErrorClass::of(error) == ErrorClass::Quota).then(|| LimitHit { until: None, said: cut(error.trim(), 300).replace('\n', " ") })
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

/// The reset time in a tool's words, on the machine's clock; `None` when there is none to read. Never a guess: a time that is not
/// in the text is not made up, and a time in the past is no reset.
pub fn reset_time(said: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    static EPOCH: OnceLock<Regex> = OnceLock::new();
    static ISO: OnceLock<Regex> = OnceLock::new();
    static CLOCK: OnceLock<Regex> = OnceLock::new();
    static IN: OnceLock<Regex> = OnceLock::new();
    // Claude Code: "Claude AI usage limit reached|1764500000".
    if let Some(c) = re(&EPOCH, r"\|\s*(\d{10}|\d{13})\b").captures(said) {
        let n: i64 = c[1].parse().ok()?;
        let secs = if c[1].len() == 13 { n / 1000 } else { n };
        return Utc.timestamp_opt(secs, 0).single().filter(|t| *t > now);
    }
    if let Some(m) = re(&ISO, r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})").find(said) {
        return DateTime::parse_from_rfc3339(m.as_str()).ok().map(|t| t.with_timezone(&Utc)).filter(|t| *t > now);
    }
    let lower = said.to_lowercase();
    if let Some(c) = re(&CLOCK, r"(?:resets?|try again|available again|retry)\s*(?:at|after)?\s*(\d{1,2})(?::(\d{2}))?\s*(am|pm)?").captures(&lower) {
        let (mut h, m): (u32, u32) = (c[1].parse().ok()?, c.get(2).map_or(Some(0), |m| m.as_str().parse().ok())?);
        match c.get(3).map(|a| a.as_str()) {
            Some("pm") if h < 12 => h += 12,
            Some("am") if h == 12 => h = 0,
            _ => {}
        }
        let time = NaiveTime::from_hms_opt(h, m, 0)?;
        let local = now.with_timezone(&Local);
        let today = Local.from_local_datetime(&local.date_naive().and_time(time)).earliest()?;
        let at = if today.with_timezone(&Utc) > now { today } else { Local.from_local_datetime(&(local.date_naive() + Duration::days(1)).and_time(time)).earliest()? };
        return Some(at.with_timezone(&Utc));
    }
    if let Some(c) = re(&IN, r"\bin\s+(\d{1,3})\s*(hours?|hrs?|h|minutes?|mins?|m)\b").captures(&lower) {
        let n: i64 = c[1].parse().ok()?;
        return Some(now + if c[2].starts_with('h') { Duration::hours(n) } else { Duration::minutes(n) });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn each_form_of_a_reset_is_read_and_garbage_is_not() {
        let now = at("2025-11-30T10:00:00Z");
        assert_eq!(reset_time("Claude AI usage limit reached|1764500000", at("2025-11-30T10:00:00Z")), Some(Utc.timestamp_opt(1_764_500_000, 0).unwrap()));
        assert_eq!(reset_time("limit |1764500000000", now), Some(Utc.timestamp_opt(1_764_500_000, 0).unwrap()), "milliseconds");
        assert_eq!(reset_time("limit |1700000000", now), None, "a time in the past is no reset");
        assert_eq!(reset_time("quota exhausted, resets 2025-12-01T04:00:00Z", now), Some(at("2025-12-01T04:00:00Z")));
        assert_eq!(reset_time("try again in 2 hours", now), Some(now + Duration::hours(2)));
        assert_eq!(reset_time("rate limit, retry in 45 minutes", now), Some(now + Duration::minutes(45)));
        assert_eq!(reset_time("everything is fine", now), None);
        assert_eq!(reset_time("", now), None);
    }

    #[test]
    fn a_clock_time_is_the_next_one_on_the_machines_clock() {
        let now = Utc::now();
        let local = now.with_timezone(&Local);
        // "resets 3pm" is the next 15:00: today when it is ahead, else tomorrow.
        let got = reset_time("You've hit your limit - resets 3pm (Europe/Zagreb)", now).unwrap().with_timezone(&Local);
        assert_eq!((got.format("%H:%M").to_string(), got > local, got - local <= Duration::hours(25)), ("15:00".to_string(), true, true));
        let got = reset_time("resets at 07:30", now).unwrap().with_timezone(&Local);
        assert_eq!(got.format("%H:%M").to_string(), "07:30");
        assert_eq!(reset_time("resets 12am", now).unwrap().with_timezone(&Local).format("%H:%M").to_string(), "00:00");
        assert_eq!(reset_time("resets 25:99", now), None);
    }

    #[test]
    fn a_coder_limit_is_the_prefixed_error_and_a_plain_failure_is_not() {
        let now = at("2025-11-30T10:00:00Z");
        let hit = from_coder_error("usage limit reached: Claude AI usage limit reached|1764500000", now).unwrap();
        assert_eq!((hit.until.is_some(), hit.said.as_str()), (true, "Claude AI usage limit reached|1764500000"));
        assert_eq!(from_coder_error("usage limit reached: out of juice", now).unwrap().until, None);
        assert!(from_coder_error("the tool exited with code 3", now).is_none());
    }
}
