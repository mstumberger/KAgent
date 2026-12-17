//! The live voice sessions of each day (usage.md section 14): one row for a day, a conversation and a live model, with how long the
//! session ran and whether the live API reported any usage. A session that reported none is listed as "not reported" with its
//! duration; the owner sees that voice ran and that its cost is unknown, never 0.

use chrono::{DateTime, Local};
use rusqlite::{params, Connection};

use super::store::{Counters, Window};

pub(super) fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS live_sessions(
           day TEXT NOT NULL, session TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL,
           seconds INTEGER NOT NULL, reported INTEGER NOT NULL,
           PRIMARY KEY(day, session, provider, model)) WITHOUT ROWID;",
    )
}

/// A live session of a day that reported no usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotReported {
    pub day: String,
    pub session: String,
    pub provider: String,
    pub model: String,
    pub seconds: u64,
}

impl Counters {
    /// A live session (or a resumed part of one) ended: its `seconds`, and whether the live API reported usage. A day's row of the same
    /// session adds the seconds, and is "reported" once any part reported.
    pub fn live_session_ended(&self, at: DateTime<Local>, session: &str, provider: &str, model: &str, seconds: u64, reported: bool) {
        let c = self.conn.lock().unwrap();
        let done = c.execute(
            "INSERT INTO live_sessions(day,session,provider,model,seconds,reported) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(day,session,provider,model) DO UPDATE SET seconds=seconds+excluded.seconds, reported=MAX(reported,excluded.reported)",
            params![Window::Day.key(at), session, provider, model, seconds as i64, i64::from(reported)],
        );
        if let Err(e) = done {
            tracing::warn!("a live voice session was not recorded: {e}");
        }
    }

    /// The live sessions from `from` to `to` (inclusive, `YYYY-MM-DD`) that reported no usage, oldest first.
    pub fn live_not_reported(&self, from: &str, to: &str) -> Vec<NotReported> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT day, session, provider, model, seconds FROM live_sessions WHERE day>=?1 AND day<=?2 AND reported=0 ORDER BY day, session") else {
            return Vec::new();
        };
        let rows = st.query_map(params![from, to], |r| Ok(NotReported { day: r.get(0)?, session: r.get(1)?, provider: r.get(2)?, model: r.get(3)?, seconds: r.get::<_, i64>(4)? as u64 }));
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The live sessions' rows before `day` go with the counters' (`prune`).
    pub(super) fn prune_live(c: &Connection, day: &str) {
        let _ = c.execute("DELETE FROM live_sessions WHERE day<?1", params![day]);
    }
}
