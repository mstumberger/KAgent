//! The activity database `<data>/tracker.sqlite` (time-tracker.md section 2): activities, and a few
//! facts the tracker keeps between runs (a pause). Times are unix seconds. Nothing in here is ever read
//! by a model: the agent's file tools refuse the file (`agent/hooks/protect.rs`).

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection};

use super::attribution::Decision;
use super::{Activity, Kind};

pub struct Store {
    pub(in crate::tracker) conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::with(Connection::open(path)?)
    }

    /// Kept in memory: when the file cannot be opened, and in tests.
    pub fn memory() -> anyhow::Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(conn: Connection) -> anyhow::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS activities(
               id INTEGER PRIMARY KEY AUTOINCREMENT, start INTEGER NOT NULL, end INTEGER NOT NULL, kind TEXT NOT NULL,
               app TEXT NOT NULL DEFAULT '', title TEXT NOT NULL DEFAULT '', project TEXT NOT NULL DEFAULT '',
               folder TEXT NOT NULL DEFAULT '', branch TEXT NOT NULL DEFAULT '',
               url TEXT NOT NULL DEFAULT '', client TEXT NOT NULL DEFAULT '');
             CREATE INDEX IF NOT EXISTS activities_start ON activities(start);
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS decisions(
               id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, project TEXT NOT NULL, evidence TEXT NOT NULL, ticket TEXT NOT NULL);",
        )?;
        conn.execute_batch(super::evidence::store::SCHEMA)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// A new activity; its id.
    pub fn insert(&self, a: &Activity) -> anyhow::Result<i64> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO activities(start, end, kind, app, title, project, folder, branch, url) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![a.start, a.end, a.kind.word(), a.app, a.title, a.project, a.folder, a.branch, a.url],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn set_end(&self, id: i64, end: i64) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("UPDATE activities SET end=?2 WHERE id=?1", params![id, end])?;
        Ok(())
    }

    /// The activities that overlap `[from, to)`, oldest first.
    pub fn between(&self, from: i64, to: i64) -> anyhow::Result<Vec<Activity>> {
        let c = self.conn.lock().unwrap();
        let mut q = c.prepare("SELECT id, start, end, kind, app, title, project, folder, branch, url FROM activities WHERE end > ?1 AND start < ?2 ORDER BY start, id")?;
        let rows = q.query_map(params![from, to], |r| {
            Ok(Activity {
                id: r.get(0)?,
                start: r.get(1)?,
                end: r.get(2)?,
                kind: Kind::from_word(&r.get::<_, String>(3)?),
                app: r.get(4)?,
                title: r.get(5)?,
                project: r.get(6)?,
                folder: r.get(7)?,
                branch: r.get(8)?,
                url: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Forgets the last `minutes` before `now`: the activities that started inside them go, one that began before them is cut to where
    /// they begin. `(deleted, cut)`.
    pub fn forget_last(&self, now: i64, minutes: u32) -> anyhow::Result<(usize, usize)> {
        let from = now - i64::from(minutes) * 60;
        let c = self.conn.lock().unwrap();
        let deleted = c.execute("DELETE FROM activities WHERE start >= ?1", params![from])?;
        let cut = c.execute("UPDATE activities SET end=?1 WHERE end > ?1 AND start < ?1", params![from])?;
        c.execute("DELETE FROM evidence WHERE start >= ?1", params![from])?;
        Ok((deleted, cut))
    }

    /// Deletes what ended before `before`, and the decisions about it.
    pub fn prune(&self, before: i64) -> anyhow::Result<usize> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM decisions WHERE at < ?1", params![before])?;
        c.execute("DELETE FROM evidence WHERE end < ?1", params![before])?;
        Ok(c.execute("DELETE FROM activities WHERE end < ?1", params![before])?)
    }

    /// The owner's answer to a question.
    pub fn add_decision(&self, d: &Decision) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("INSERT INTO decisions(at, project, evidence, ticket) VALUES (?1,?2,?3,?4)", params![d.at, d.project, d.evidence, d.ticket])?;
        Ok(())
    }

    /// The decisions made about evidence that began at or after `from`.
    pub fn decisions(&self, from: i64) -> Vec<Decision> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT at, project, evidence, ticket FROM decisions WHERE at >= ?1 ORDER BY at, id") else { return Vec::new() };
        let rows = q.query_map(params![from], |r| Ok(Decision { at: r.get(0)?, project: r.get(1)?, evidence: r.get(2)?, ticket: r.get(3)? }));
        rows.map(|r| r.flatten().collect()).unwrap_or_default()
    }

    /// The owner already answered for this evidence (a decision about it that began at or after `since`).
    pub fn decided(&self, project: &str, evidence: &str, since: i64) -> bool {
        self.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM decisions WHERE project=?1 AND evidence=?2 AND at>=?3", params![project, evidence, since], |r| r.get::<_, i64>(0)).is_ok_and(|n| n > 0)
    }

    /// Deletes one activity; whether there was one.
    pub fn delete(&self, id: i64) -> anyhow::Result<bool> {
        Ok(self.conn.lock().unwrap().execute("DELETE FROM activities WHERE id=?1", params![id])? > 0)
    }

    /// Empties the store.
    pub fn clear(&self) -> anyhow::Result<usize> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM decisions", [])?;
        c.execute("DELETE FROM evidence", [])?;
        c.execute("DELETE FROM evidence_runs", [])?;
        let n = c.execute("DELETE FROM activities", [])?;
        let _ = c.execute_batch("VACUUM");
        Ok(n)
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.conn.lock().unwrap().query_row("SELECT value FROM meta WHERE key=?1", params![key], |r| r.get(0)).ok()
    }

    pub fn set_meta(&self, key: &str, value: Option<&str>) -> anyhow::Result<()> {
        let c = self.conn.lock().unwrap();
        match value {
            Some(v) => c.execute("INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=?2", params![key, v])?,
            None => c.execute("DELETE FROM meta WHERE key=?1", params![key])?,
        };
        Ok(())
    }
}
