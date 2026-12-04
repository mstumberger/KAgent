//! `<data>/markets.sqlite` (markets.md sections 4 and 5): the items seen, the events, the state of each feed, quotes and daily history. Times are
//! unix seconds. Events are kept as JSON next to the two columns that are searched.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use super::fetch::FeedState;
use super::types::Event;

pub struct Store {
    pub(super) conn: Mutex<Connection>,
}

/// Seen items are forgotten after a week, events after a month.
const ITEM_KEEP: i64 = 7 * 86_400;
const EVENT_KEEP: i64 = 30 * 86_400;

impl Store {
    /// Holdings are in this file (markets.md 14.1): it and its WAL files are the owner's alone (0600).
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let store = Self::with(Connection::open(path)?)?;
        for suffix in ["", "-wal", "-shm"] {
            let mut f = path.as_os_str().to_owned();
            f.push(suffix);
            let _ = std::fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        }
        Ok(store)
    }

    pub fn memory() -> anyhow::Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(conn: Connection) -> anyhow::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS items(key TEXT PRIMARY KEY, seen INTEGER NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS events(id TEXT PRIMARY KEY, ts INTEGER NOT NULL, urgency TEXT NOT NULL, body TEXT NOT NULL) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS events_ts ON events(ts);
             CREATE TABLE IF NOT EXISTS feeds(
               id TEXT PRIMARY KEY, etag TEXT, last_modified TEXT, last_fetch INTEGER NOT NULL DEFAULT 0, last_ok INTEGER NOT NULL DEFAULT 0,
               failures INTEGER NOT NULL DEFAULT 0, next_try INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '',
               title TEXT NOT NULL DEFAULT '', items INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS quotes(asset TEXT NOT NULL, ts INTEGER NOT NULL, price REAL NOT NULL, source TEXT NOT NULL, delayed INTEGER NOT NULL DEFAULT 0, prev REAL, open REAL, PRIMARY KEY(asset, ts)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS daily(asset TEXT NOT NULL, day TEXT NOT NULL, open REAL NOT NULL, high REAL NOT NULL, low REAL NOT NULL, close REAL NOT NULL, volume REAL NOT NULL, PRIMARY KEY(asset, day)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS lots(id INTEGER PRIMARY KEY AUTOINCREMENT, ticker TEXT NOT NULL, qty INTEGER NOT NULL, price INTEGER NOT NULL, date TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '');
             CREATE TABLE IF NOT EXISTS stops(ticker TEXT PRIMARY KEY, price INTEGER NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// Whether the item is new; it is marked seen.
    pub fn first_sight(&self, key: &str, now: i64) -> anyhow::Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.execute("INSERT OR IGNORE INTO items(key, seen) VALUES (?1, ?2)", params![key, now])? > 0)
    }

    pub fn save_event(&self, e: &Event) -> anyhow::Result<()> {
        let body = serde_json::to_string(e)?;
        self.conn.lock().unwrap().execute("INSERT OR REPLACE INTO events(id, ts, urgency, body) VALUES (?1, ?2, ?3, ?4)", params![e.id, e.last_ts, e.urgency.name(), body])?;
        Ok(())
    }

    pub fn event(&self, id: &str) -> Option<Event> {
        let c = self.conn.lock().unwrap();
        let body: String = c.query_row("SELECT body FROM events WHERE id=?1", params![id], |r| r.get(0)).optional().ok()??;
        serde_json::from_str(&body).ok()
    }

    /// Events whose last report is at or after `since`, newest first.
    pub fn events_since(&self, since: i64, limit: usize) -> Vec<Event> {
        let c = self.conn.lock().unwrap();
        let Ok(mut q) = c.prepare("SELECT body FROM events WHERE ts >= ?1 ORDER BY ts DESC LIMIT ?2") else { return Vec::new() };
        let rows = q.query_map(params![since, limit as i64], |r| r.get::<_, String>(0));
        rows.map(|rows| rows.flatten().filter_map(|b| serde_json::from_str(&b).ok()).collect()).unwrap_or_default()
    }

    pub fn feed_state(&self, id: &str) -> FeedState {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT etag, last_modified, last_fetch, last_ok, failures, next_try, error, title, items FROM feeds WHERE id=?1", params![id], |r| {
            Ok(FeedState { id: id.to_string(), etag: r.get(0)?, last_modified: r.get(1)?, last_fetch: r.get(2)?, last_ok: r.get(3)?, failures: r.get(4)?, next_try: r.get(5)?, error: r.get(6)?, title: r.get(7)?, items: r.get(8)? })
        })
        .optional()
        .ok()
        .flatten()
        .unwrap_or(FeedState { id: id.to_string(), ..FeedState::default() })
    }

    pub fn save_feed_state(&self, s: &FeedState) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO feeds(id, etag, last_modified, last_fetch, last_ok, failures, next_try, error, title, items) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![s.id, s.etag, s.last_modified, s.last_fetch, s.last_ok, s.failures, s.next_try, s.error, s.title, s.items],
        )?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.conn.lock().unwrap().query_row("SELECT value FROM meta WHERE key=?1", params![key], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)", params![key, value])?;
        Ok(())
    }

    pub fn del_meta(&self, key: &str) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("DELETE FROM meta WHERE key=?1", params![key])?;
        Ok(())
    }

    /// Old items and events go.
    pub fn prune(&self, now: i64) -> anyhow::Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM items WHERE seen < ?1", params![now - ITEM_KEEP])?;
        c.execute("DELETE FROM events WHERE ts < ?1", params![now - EVENT_KEEP])?;
        c.execute("DELETE FROM quotes WHERE ts < ?1", params![now - 48 * 3600])?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::markets::types::Urgency;

    pub fn event(id: &str, ts: i64) -> Event {
        Event { id: id.into(), title: "T".into(), first_ts: ts, last_ts: ts, sources: vec![], assets: vec![], tags: vec![], classes: vec![], types: vec![], opinion: None, urgency: Urgency::Digest, rule: String::new(), why: String::new(), numbers: vec![], kind: "news".into(), alerted: None, held: false, told: vec![] }
    }

    #[test]
    fn items_events_and_feed_state_round_trip_and_old_ones_go() {
        let s = Store::memory().unwrap();
        assert!(s.first_sight("a", 100).unwrap() && !s.first_sight("a", 101).unwrap());
        s.save_event(&event("e1", 1000)).unwrap();
        s.save_event(&event("e2", 2000)).unwrap();
        assert_eq!(s.events_since(1500, 10).len(), 1);
        assert_eq!(s.events_since(0, 10)[0].id, "e2", "newest first");
        assert_eq!(s.event("e1").unwrap().last_ts, 1000);
        assert!(s.event("none").is_none());
        let st = FeedState { id: "f".into(), etag: Some("x".into()), failures: 2, ..FeedState::default() };
        s.save_feed_state(&st).unwrap();
        assert_eq!(s.feed_state("f"), st);
        assert_eq!(s.feed_state("other").failures, 0);
        s.set_meta("k", "v").unwrap();
        assert_eq!(s.meta("k").as_deref(), Some("v"));
        s.prune(1000 + EVENT_KEEP + 1).unwrap();
        assert!(s.event("e1").is_none() && s.event("e2").is_some());
        assert!(s.first_sight("a", 5).unwrap(), "a week later an item is new again");
    }
}
