//! Local time in one place (time-tracker.md section 12.1): the zone, a worklog's start as Jira wants it, a local day, the slot rounding.
//! The known bug of sending local time as UTC is impossible here: a start is a unix instant, and the offset written is the one in force at
//! that instant.

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};

/// A zone is what says how far local time is from UTC at an instant. The machine's has a daylight saving change; a test gives one that
/// changes on a day it names.
pub trait Zone: Send + Sync {
    /// Seconds east of UTC at the unix instant `utc`.
    fn offset_at(&self, utc: i64) -> i32;

    /// The unix instant of a local wall time: the earlier when it happens twice, and the one after the gap when it never happens.
    fn local_to_utc(&self, local: NaiveDateTime) -> i64 {
        let n = local.and_utc().timestamp();
        let mut found: Vec<i64> = [n - 86_400, n + 86_400].iter().map(|t| self.offset_at(*t)).filter_map(|off| {
            let t = n - i64::from(off);
            (self.offset_at(t) == off).then_some(t)
        }).collect();
        found.sort_unstable();
        found.first().copied().unwrap_or_else(|| n - i64::from(self.offset_at(n - 86_400)))
    }
}

/// The machine's zone.
pub struct LocalZone;

impl Zone for LocalZone {
    fn offset_at(&self, utc: i64) -> i32 {
        Local.timestamp_opt(utc, 0).single().map_or(0, |t| t.offset().local_minus_utc())
    }
}

/// The local wall time of an instant.
pub fn local_of(zone: &dyn Zone, utc: i64) -> NaiveDateTime {
    chrono::DateTime::from_timestamp(utc + i64::from(zone.offset_at(utc)), 0).map_or(NaiveDateTime::MIN, |t| t.naive_utc())
}

/// The local date of an instant.
pub fn local_date(zone: &dyn Zone, utc: i64) -> NaiveDate {
    local_of(zone, utc).date()
}

/// `[start, end)` of a local day, in unix seconds (23 or 25 hours on a change day).
pub fn day_range(zone: &dyn Zone, date: NaiveDate) -> (i64, i64) {
    let at = |d: NaiveDate| zone.local_to_utc(d.and_hms_opt(0, 0, 0).unwrap_or_default());
    (at(date), at(date.succ_opt().unwrap_or(date)))
}

/// A start as Jira takes it: `2026-11-27T08:15:00.000+0100`.
pub fn format_started(zone: &dyn Zone, utc: i64) -> String {
    let off = zone.offset_at(utc);
    let sign = if off < 0 { '-' } else { '+' };
    let a = off.abs();
    format!("{}.000{sign}{:02}{:02}", local_of(zone, utc).format("%Y-%m-%dT%H:%M:%S"), a / 3600, a % 3600 / 60)
}

/// A start as Jira writes it: `+0100`, `+01:00` or `Z`.
pub fn parse_started(text: &str) -> Option<i64> {
    let t = text.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) {
        return Some(d.timestamp());
    }
    let n = t.len();
    if n > 5 && matches!(t.as_bytes()[n - 5], b'+' | b'-') && t[n - 4..].bytes().all(|b| b.is_ascii_digit()) {
        let fixed = format!("{}:{}", &t[..n - 2], &t[n - 2..]);
        return chrono::DateTime::parse_from_rfc3339(&fixed).ok().map(|d| d.timestamp());
    }
    None
}

/// The nearest multiple of `slot_min` minutes (half rounds up); a positive duration is never rounded to zero.
pub fn round_slots(seconds: i64, slot_min: u32) -> i64 {
    let slot = i64::from(slot_min.max(1)) * 60;
    if seconds <= 0 {
        return 0;
    }
    ((seconds + slot / 2) / slot).max(1) * slot
}

/// Hours with two decimals.
pub fn hours(seconds: i64) -> f64 {
    (seconds as f64 / 36.0).round() / 100.0
}
