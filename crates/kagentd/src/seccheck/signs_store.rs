//! What is kept of the attack signs per server (security-checks.md section 19.2), in `seccheck.sqlite`: where the logs were read up to,
//! how often a pass failed in a row and what the last pass said. Numbers and fixed sentences only, never a byte of a log.

use super::signs_read::Row;
use super::signs_run::FAILURES_MAX;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::signs_cursor::Cursor;
use super::store::Store;

/// What the last pass of a server said, for the page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Report {
    pub at: i64,
    /// A fixed sentence.
    pub state: String,
    /// Fixed sentences, at most with a number in them.
    pub notes: Vec<String>,
    pub judged: u64,
    pub unparsed: u64,
    pub dropped: u64,
}

/// Whether one of the two logs was ever read, and in how many passes in a row it has not been since.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Seen {
    pub read: bool,
    pub lost: u32,
}

impl Seen {
    /// Notes one pass; `true` once, when a log that was read is unreadable for the third pass in a row.
    pub fn lost(&mut self, row: &Row) -> bool {
        if matches!(row, Row::Said(_)) {
            *self = Self { read: true, lost: 0 };
        } else if self.read {
            self.lost = self.lost.saturating_add(1);
        }
        self.lost == FAILURES_MAX
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    pub cursor: Cursor,
    /// Failed passes in a row.
    pub failures: u32,
    pub logins: Seen,
    pub web: Seen,
    pub last: Option<Report>,
}

impl Store {
    /// A row that cannot be read counts as none: the next pass then judges nothing, as a first one.
    pub fn signs_record(&self, target: &str) -> rusqlite::Result<Option<Record>> {
        let data: Option<String> = self.conn().query_row("SELECT data FROM signs WHERE target=?1", [target], |r| r.get(0)).optional()?;
        Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
    }

    pub fn signs_keep(&self, target: &str, record: &Record) -> rusqlite::Result<()> {
        let data = serde_json::to_string(record).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        self.conn().execute("INSERT OR REPLACE INTO signs(target, data) VALUES(?1, ?2)", params![target, data])?;
        Ok(())
    }

    /// Forgets every server that is not in `keep`; returns how many went.
    pub fn signs_keep_only(&self, keep: &[&str]) -> rusqlite::Result<usize> {
        let held: Vec<String> = {
            let c = self.conn();
            let mut q = c.prepare("SELECT target FROM signs")?;
            let rows = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            rows
        };
        let mut gone = 0;
        for target in held.iter().filter(|t| !keep.contains(&t.as_str())) {
            gone += self.conn().execute("DELETE FROM signs WHERE target=?1", [target])?;
        }
        Ok(gone)
    }
}
