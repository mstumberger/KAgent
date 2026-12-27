//! The hold of unattended work while Claude Code is at its limit (factory.md section 10.4), shared by the self queue and the queue of a move
//! to `todo` (section 12.5): a limit that was seen holds until its reset, and a parked run until it goes on.

use chrono::{DateTime, Duration, Local, Utc};
use kagent_core::workflow::RunState;
use serde::{Deserialize, Serialize};

use super::Desk;

/// A limit that gave no reset time holds this long.
const LIMIT_HOURS: i64 = 5;

/// The last Claude Code limit seen (`<data>/desk/limit.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub until: DateTime<Utc>,
    pub said: String,
}

/// Why nothing starts now, and until when if that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub why: String,
    pub until: Option<DateTime<Utc>>,
}

/// The first moment of the next local day.
pub fn next_day(now: DateTime<Utc>) -> DateTime<Utc> {
    let tomorrow = now.with_timezone(&Local).date_naive() + Duration::days(1);
    tomorrow.and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(Local).earliest()).map_or(now + Duration::hours(1), |t| t.with_timezone(&Utc))
}

impl Desk {
    /// A Claude Code limit was seen: kept until its reset, or for five hours.
    pub fn limit_seen(&self, said: &str, now: DateTime<Utc>) {
        let until = kagent_core::workflow::limit::reset_time(said, now).filter(|t| *t > now).unwrap_or(now + Duration::hours(LIMIT_HOURS));
        let said = crate::tickets::outcome::make::clean(said, 200);
        if let Err(e) = self.files.save_limit(&Limit { until, said }) {
            tracing::warn!("Claude Code's limit was not written: {e}");
        }
    }

    /// Why no unattended plan may start now, or `None`.
    pub fn held(&self, now: DateTime<Utc>) -> Option<Hold> {
        let local = |t: DateTime<Utc>| t.with_timezone(&Local).format("%H:%M").to_string();
        if let Some(l) = self.files.limit().filter(|l| l.until > now) {
            return Some(Hold { why: format!("Waits: Claude Code's usage limit was reached ({}); it is kept for you until {}.", l.said, local(l.until)), until: Some(l.until) });
        }
        let engine = self.engine.get()?;
        let parked = engine.list(None).into_iter().filter(|r| r.state == RunState::Parked).min_by_key(|r| r.parked_until)?;
        let until = parked.parked_until.map_or("it goes on".to_string(), local);
        // No time of its own: the run that goes on wakes the queue.
        Some(Hold { why: format!("Waits: run {} is parked for a usage limit; the rest is kept for you until {until}.", parked.id), until: None })
    }
}
