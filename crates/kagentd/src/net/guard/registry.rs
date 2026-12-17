//! The registry of KAgent's router entries and the owner's lists, in `net.sqlite` (docs/specs/network-guard.md section 8). Unblock
//! and undo delete only what is here (S-11); the caps count from here (S-06).

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use super::limits::Counts;

/// One block entry KAgent made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRow {
    pub id: String,
    pub list: String,
    pub target: String,
    pub router_id: String,
    pub reason: String,
    /// `click`, `voice`, `agent` or `undo`.
    pub by: String,
    pub created: i64,
    pub expires: i64,
}

pub struct Registry {
    conn: Mutex<Connection>,
}

impl Registry {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS guard_blocks(id TEXT PRIMARY KEY, list TEXT, target TEXT, router_id TEXT, reason TEXT, alert_id TEXT, by TEXT, created INTEGER, expires INTEGER, ended INTEGER, end_reason TEXT);
             CREATE INDEX IF NOT EXISTS guard_blocks_router ON guard_blocks(router_id);
             CREATE TABLE IF NOT EXISTS guard_lists(kind TEXT, value TEXT, note TEXT, created INTEGER, PRIMARY KEY(kind, value));
             CREATE TABLE IF NOT EXISTS guard_names(mac TEXT PRIMARY KEY, name TEXT, updated INTEGER);",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn insert(&self, b: &BlockRow) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO guard_blocks(id,list,target,router_id,reason,by,created,expires) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![b.id, b.list, b.target, b.router_id, b.reason, b.by, b.created, b.expires],
        )?;
        Ok(())
    }

    /// Active entries (not ended, not expired) and the blocks made in the last minute and hour.
    pub fn counts(&self, now: i64) -> Counts {
        let c = self.conn.lock().unwrap();
        let n = |sql: &str, t: i64| c.query_row(sql, [t], |r| r.get::<_, i64>(0)).unwrap_or(0).clamp(0, i64::from(u32::MAX)) as u32;
        Counts {
            active: n("SELECT COUNT(*) FROM guard_blocks WHERE ended IS NULL AND expires > ?1", now),
            last_minute: n("SELECT COUNT(*) FROM guard_blocks WHERE created > ?1", now - 60),
            last_hour: n("SELECT COUNT(*) FROM guard_blocks WHERE created > ?1", now - 3600),
        }
    }

    /// The values of one list (`trusted`, `never_block`, `never_quarantine`).
    pub fn list(&self, kind: &str) -> Vec<String> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT value FROM guard_lists WHERE kind=?1 ORDER BY value") else { return vec![] };
        st.query_map([kind], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The owner's list with its notes (`value`, `note`), for the read routes.
    pub fn entries(&self, kind: &str) -> Vec<(String, String)> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT value, COALESCE(note,'') FROM guard_lists WHERE kind=?1 ORDER BY value") else { return vec![] };
        st.query_map([kind], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The blocks that are active now (not ended, not expired), newest first. Read only.
    pub fn active_rows(&self, now: i64) -> Vec<BlockRow> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id,list,target,router_id,COALESCE(reason,''),COALESCE(by,''),created,expires FROM guard_blocks WHERE ended IS NULL AND expires > ?1 ORDER BY created DESC") else { return vec![] };
        st.query_map([now], |r| Ok(BlockRow { id: r.get(0)?, list: r.get(1)?, target: r.get(2)?, router_id: r.get(3)?, reason: r.get(4)?, by: r.get(5)?, created: r.get(6)?, expires: r.get(7)? }))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// The registry's row of a router entry that is still active: the router's `.id`, the same target, not ended, not expired (S-11).
    pub fn active_block(&self, router_id: &str, target: &str, now: i64) -> Option<String> {
        let c = self.conn.lock().unwrap();
        c.query_row(
            "SELECT id FROM guard_blocks WHERE router_id=?1 AND target=?2 AND ended IS NULL AND expires > ?3 ORDER BY created DESC LIMIT 1",
            params![router_id, target, now],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn end(&self, id: &str, reason: &str, now: i64) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("UPDATE guard_blocks SET ended=?2, end_reason=?3 WHERE id=?1 AND ended IS NULL", params![id, now, reason])?;
        Ok(())
    }

    /// Adds one value to a list (or changes its note).
    pub fn add_entry(&self, kind: &str, value: &str, note: &str, now: i64) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("INSERT OR REPLACE INTO guard_lists(kind,value,note,created) VALUES(?1,?2,?3,?4)", params![kind, value, note, now])?;
        Ok(())
    }

    pub fn remove_entry(&self, kind: &str, value: &str) -> anyhow::Result<()> {
        self.conn.lock().unwrap().execute("DELETE FROM guard_lists WHERE kind=?1 AND value=?2", params![kind, value])?;
        Ok(())
    }

    /// Replaces a whole list in one transaction.
    pub fn replace_list(&self, kind: &str, values: &[(String, String)], now: i64) -> anyhow::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM guard_lists WHERE kind=?1", [kind])?;
        for (v, n) in values {
            tx.execute("INSERT OR REPLACE INTO guard_lists(kind,value,note,created) VALUES(?1,?2,?3,?4)", params![kind, v, n, now])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Tests add to a list here.
    #[cfg(test)]
    pub fn add_list(&self, kind: &str, value: &str, now: i64) {
        self.add_entry(kind, value, "", now).unwrap();
    }

    /// The row of a block by KAgent's own id, when it is still active (not ended).
    pub fn row(&self, id: &str) -> Option<BlockRow> {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT id,list,target,router_id,COALESCE(reason,''),COALESCE(by,''),created,expires FROM guard_blocks WHERE id=?1 AND ended IS NULL", [id], row_of).optional().ok().flatten()
    }

    /// Every row not ended, expired or not: what the reconcile compares with the router.
    pub fn unended(&self) -> Vec<BlockRow> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id,list,target,router_id,COALESCE(reason,''),COALESCE(by,''),created,expires FROM guard_blocks WHERE ended IS NULL") else { return vec![] };
        st.query_map([], row_of).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Every router `.id` KAgent ever wrote (ended rows too): an entry of KAgent's lists not among them was made by someone else.
    pub fn known_router_ids(&self) -> std::collections::HashSet<String> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT router_id FROM guard_blocks WHERE router_id <> ''") else { return Default::default() };
        st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Rows that ended since `since` (failed attempts left out), newest first: (row, ended, reason).
    pub fn ended_since(&self, since: i64) -> Vec<(BlockRow, i64, String)> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id,list,target,router_id,COALESCE(reason,''),COALESCE(by,''),created,expires,ended,COALESCE(end_reason,'') FROM guard_blocks WHERE ended IS NOT NULL AND ended >= ?1 AND COALESCE(end_reason,'') <> 'failed' ORDER BY ended DESC LIMIT 100") else { return vec![] };
        st.query_map([since], |r| Ok((row_of(r)?, r.get(8)?, r.get(9)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The failed attempts of a list that have not expired: an entry the router applied after all, while the lookup failed too, is
    /// one of them (section 22.7).
    pub fn failed(&self, list: &str, now: i64) -> Vec<BlockRow> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id,list,target,router_id,COALESCE(reason,''),COALESCE(by,''),created,expires FROM guard_blocks WHERE list=?1 AND end_reason='failed' AND router_id='' AND expires > ?2 ORDER BY created DESC") else { return vec![] };
        st.query_map(params![list, now], row_of).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Take over a failed attempt's entry: the row gets the router's `.id` and is active again. Only a row that is still a failed one.
    pub fn adopt(&self, id: &str, router_id: &str) -> bool {
        let n = self.conn.lock().unwrap().execute("UPDATE guard_blocks SET router_id=?2, ended=NULL, end_reason=NULL WHERE id=?1 AND end_reason='failed' AND router_id=''", params![id, router_id]);
        n.is_ok_and(|n| n == 1)
    }

    pub fn set_alert(&self, id: &str, alert: &str) {
        let _ = self.conn.lock().unwrap().execute("UPDATE guard_blocks SET alert_id=?2 WHERE id=?1", params![id, alert]);
    }

    /// The owner's names of devices, by MAC (lower case).
    pub fn names(&self) -> std::collections::HashMap<String, String> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT mac, name FROM guard_names") else { return Default::default() };
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// An empty name clears it.
    pub fn set_name(&self, mac: &str, name: &str, now: i64) -> anyhow::Result<()> {
        let c = self.conn.lock().unwrap();
        if name.is_empty() {
            c.execute("DELETE FROM guard_names WHERE mac=?1", [mac])?;
        } else {
            c.execute("INSERT OR REPLACE INTO guard_names(mac,name,updated) VALUES(?1,?2,?3)", params![mac, name, now])?;
        }
        Ok(())
    }
}

fn row_of(r: &rusqlite::Row) -> rusqlite::Result<BlockRow> {
    Ok(BlockRow { id: r.get(0)?, list: r.get(1)?, target: r.get(2)?, router_id: r.get(3)?, reason: r.get(4)?, by: r.get(5)?, created: r.get(6)?, expires: r.get(7)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, created: i64, expires: i64) -> BlockRow {
        BlockRow { id: id.into(), list: "kagent-block".into(), target: "203.0.113.9".into(), router_id: format!("*{id}"), reason: "kagent: x".into(), by: "agent".into(), created, expires }
    }

    #[test]
    fn counts_lists_and_ending() {
        let d = tempfile::tempdir().unwrap();
        let r = Registry::open(&d.path().join("net.sqlite")).unwrap();
        let now = 1_000_000;
        r.insert(&row("A", now - 30, now + 3600)).unwrap();
        r.insert(&row("B", now - 600, now + 3600)).unwrap();
        r.insert(&row("C", now - 7200, now - 10)).unwrap();
        assert_eq!(r.counts(now), Counts { active: 2, last_minute: 1, last_hour: 2 });
        assert_eq!(r.active_block("*A", "203.0.113.9", now), Some("A".into()));
        assert_eq!(r.active_block("*A", "203.0.113.10", now), None, "another target");
        assert_eq!(r.active_block("*C", "203.0.113.9", now), None, "expired");
        r.end("A", "unblocked", now).unwrap();
        assert_eq!(r.active_block("*A", "203.0.113.9", now), None);
        assert_eq!(r.counts(now).active, 1);
        r.add_list("never_block", "203.0.113.200", now);
        assert_eq!(r.list("never_block"), vec!["203.0.113.200".to_string()]);
        assert!(r.list("trusted").is_empty());
        // The tables are additive: opening again keeps the rows.
        drop(r);
        let again = Registry::open(&d.path().join("net.sqlite")).unwrap();
        assert_eq!(again.counts(now).active, 1);
    }
}
