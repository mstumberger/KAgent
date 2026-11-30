//! The evidence tables of `tracker.sqlite` (time-tracker.md section 11.1).

use rusqlite::params;

use super::Item;
use crate::tracker::store::Store;

/// How one run of one collector ended.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunRow {
    pub source: String,
    pub at: i64,
    /// `ok`, `notAvailable`, `error` or `notRun`.
    pub status: String,
    pub note: String,
    pub count: usize,
    pub truncated: bool,
}

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS evidence(
       id INTEGER PRIMARY KEY AUTOINCREMENT, day TEXT NOT NULL, source TEXT NOT NULL, kind TEXT NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL,
       title TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '', folder TEXT NOT NULL DEFAULT '', key TEXT NOT NULL, UNIQUE(source, key));
     CREATE INDEX IF NOT EXISTS evidence_day ON evidence(day);
     CREATE TABLE IF NOT EXISTS evidence_runs(
       day TEXT NOT NULL, source TEXT NOT NULL, at INTEGER NOT NULL, status TEXT NOT NULL, note TEXT NOT NULL DEFAULT '',
       count INTEGER NOT NULL DEFAULT 0, truncated INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(day, source));";

impl Store {
    /// Replaces the day's items of one collector with `items` and records how the run ended (one transaction).
    pub fn replace_evidence(&self, day: &str, run: &RunRow, items: &[Item]) -> anyhow::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM evidence WHERE day=?1 AND source=?2", params![day, run.source])?;
        for i in items {
            tx.execute(
                "INSERT INTO evidence(day, source, kind, start, end, title, detail, folder, key) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(source, key) DO UPDATE SET day=?1, kind=?3, start=?4, end=?5, title=?6, detail=?7, folder=?8",
                params![day, i.source, i.kind, i.start, i.end, i.title, i.detail, i.folder, i.key],
            )?;
        }
        tx.execute(
            "INSERT INTO evidence_runs(day, source, at, status, note, count, truncated) VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(day, source) DO UPDATE SET at=?3, status=?4, note=?5, count=?6, truncated=?7",
            params![day, run.source, run.at, run.status, run.note, run.count as i64, run.truncated],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// How a run ended, without touching the items (a collector that is filled live).
    pub fn record_run(&self, day: &str, run: &RunRow) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO evidence_runs(day, source, at, status, note, count, truncated) VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(day, source) DO UPDATE SET at=?3, status=?4, note=?5, count=?6, truncated=?7",
            params![day, run.source, run.at, run.status, run.note, run.count as i64, run.truncated],
        )?;
        Ok(())
    }

    /// One item that is kept live (a call): inserted, or its end moved on.
    pub fn upsert_evidence(&self, day: &str, i: &Item) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO evidence(day, source, kind, start, end, title, detail, folder, key) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(source, key) DO UPDATE SET end=MAX(end, ?5)",
            params![day, i.source, i.kind, i.start, i.end, i.title, i.detail, i.folder, i.key],
        )?;
        Ok(())
    }

    pub fn evidence(&self, day: &str) -> Vec<Item> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT id, source, kind, start, end, title, detail, folder, key FROM evidence WHERE day=?1 ORDER BY start, id") else { return Vec::new() };
        let rows = q.query_map(params![day], |r| {
            Ok(Item { id: r.get(0)?, source: r.get(1)?, kind: r.get(2)?, start: r.get(3)?, end: r.get(4)?, title: r.get(5)?, detail: r.get(6)?, folder: r.get(7)?, key: r.get(8)? })
        });
        rows.map(|r| r.flatten().collect()).unwrap_or_default()
    }

    pub fn evidence_runs(&self, day: &str) -> Vec<RunRow> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT source, at, status, note, count, truncated FROM evidence_runs WHERE day=?1") else { return Vec::new() };
        let rows = q.query_map(params![day], |r| Ok(RunRow { source: r.get(0)?, at: r.get(1)?, status: r.get(2)?, note: r.get(3)?, count: r.get::<_, i64>(4)? as usize, truncated: r.get(5)? }));
        rows.map(|r| r.flatten().collect()).unwrap_or_default()
    }

    /// A day's evidence and the record of its runs go; how many items.
    pub fn delete_evidence_day(&self, day: &str) -> anyhow::Result<usize> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM evidence_runs WHERE day=?1", params![day])?;
        Ok(c.execute("DELETE FROM evidence WHERE day=?1", params![day])?)
    }
}
