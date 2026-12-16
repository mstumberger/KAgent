//! The DNS questions per device, in `net.sqlite` (docs/specs/network-guard.md sections 8 and 23.8): kept `dns.retentionHours`, at most
//! 200,000 rows, oldest first out. Names arrive cleaned by the parser; they are cleaned again when shown.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection};

/// The most rows the table keeps (S-20).
pub const MAX_ROWS: i64 = 200_000;

/// One question: when, the name, its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub ts: i64,
    pub name: String,
    pub qtype: u16,
}

pub struct DnsQueries {
    conn: Mutex<Connection>,
}

impl DnsQueries {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS dns_queries(device TEXT, name TEXT, qtype INTEGER, ts INTEGER);
             CREATE INDEX IF NOT EXISTS dns_queries_device ON dns_queries(device, ts);",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn record(&self, device: &str, rows: &[Row]) -> anyhow::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        for r in rows {
            tx.execute("INSERT INTO dns_queries(device,name,qtype,ts) VALUES(?1,?2,?3,?4)", params![device, r.name, r.qtype, r.ts])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A device's questions since `since`, newest first, at most `limit`, and how many there are in all.
    pub fn rows(&self, device: &str, since: i64, limit: usize) -> (Vec<Row>, usize) {
        let c = self.conn.lock().unwrap();
        let total = c.query_row("SELECT COUNT(*) FROM dns_queries WHERE device=?1 AND ts>=?2", params![device, since], |r| r.get::<_, i64>(0)).unwrap_or(0).max(0) as usize;
        let Ok(mut st) = c.prepare("SELECT ts, name, qtype FROM dns_queries WHERE device=?1 AND ts>=?2 ORDER BY ts DESC, rowid DESC LIMIT ?3") else { return (vec![], total) };
        let rows = st.query_map(params![device, since, limit as i64], |r| Ok(Row { ts: r.get(0)?, name: r.get(1)?, qtype: r.get::<_, i64>(2)?.clamp(0, 65535) as u16 })).map(|rows| rows.flatten().collect()).unwrap_or_default();
        (rows, total)
    }

    pub fn count(&self) -> i64 {
        self.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM dns_queries", [], |r| r.get(0)).unwrap_or(0)
    }

    /// Older than `hours` out, then everything past `max` rows (oldest first).
    pub fn prune(&self, now: i64, hours: u32, max: i64) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("DELETE FROM dns_queries WHERE ts < ?1", [now - i64::from(hours) * 3600]);
        let _ = c.execute("DELETE FROM dns_queries WHERE rowid IN (SELECT rowid FROM dns_queries ORDER BY ts DESC, rowid DESC LIMIT -1 OFFSET ?1)", [max]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_kept_per_device_pruned_by_age_and_capped() {
        let d = tempfile::tempdir().unwrap();
        let q = DnsQueries::open(&d.path().join("net.sqlite")).unwrap();
        let now = 1_000_000;
        let row = |ts: i64, name: &str| Row { ts, name: name.into(), qtype: 1 };
        q.record("192.168.88.20", &[row(now - 30 * 3600, "old.example"), row(now - 60, "a.example"), row(now - 30, "b.example")]).unwrap();
        q.record("192.168.88.21", &[row(now - 10, "other.example")]).unwrap();
        let (rows, total) = q.rows("192.168.88.20", now - 3600, 10);
        assert_eq!((rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), total), (vec!["b.example", "a.example"], 2), "newest first, one device");
        q.prune(now, 24, MAX_ROWS);
        assert_eq!(q.count(), 3, "the row older than 24 hours is gone");
        q.prune(now, 24, 2);
        assert_eq!(q.count(), 2, "the cap keeps the newest");
        assert_eq!(q.rows("192.168.88.20", 0, 10).0.len(), 1);
    }
}
