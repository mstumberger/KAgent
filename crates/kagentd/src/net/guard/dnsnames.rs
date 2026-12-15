//! DNS names of remote addresses, from the router's DNS cache (docs/specs/network-guard.md sections 8 and 10): A and AAAA entries
//! only, read with the poll every 2 minutes, kept per address for `netguard.retentionDays.names`. The names are the network's text:
//! cleaned, and a name that is not a plain host name is dropped (S-21). No lookup is ever made by KAgent (no leak).

use std::net::IpAddr;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection};
use serde_json::Value;

use super::clean;

/// Entries of the router's cache read in one poll (a cache holds a few thousand).
pub const MAX_ENTRIES: usize = 20_000;
/// Rows kept at most, whatever the retention (the oldest go first).
pub const MAX_ROWS: i64 = 200_000;

/// The router's cache entries as (address, name): A and AAAA only, the name cleaned (253), lower case, no trailing dot, and only
/// letters, digits, `-`, `_` and `.` (anything else is not a host name and is dropped, not shown).
pub fn parse_cache(cache: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in cache.as_array().into_iter().flatten().take(MAX_ENTRIES) {
        let kind = e.get("type").and_then(Value::as_str).unwrap_or("");
        if kind != "A" && kind != "AAAA" {
            continue;
        }
        let Some(addr) = e.get("data").and_then(Value::as_str).and_then(|d| d.trim().parse::<IpAddr>().ok()) else { continue };
        let cleaned = clean::line(e.get("name").and_then(Value::as_str).unwrap_or(""), clean::DNS).to_lowercase();
        // A name cut by the cleaner ends in "...": it is not the name any more.
        let name = cleaned.trim_end_matches('.');
        if name.is_empty() || cleaned.ends_with("...") || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
            continue;
        }
        out.push((addr.to_string(), name.to_string()));
    }
    out
}

/// The labels of a name, lower case: `xmr.pool.example` -> `[xmr, pool, example]`.
fn labels(name: &str) -> Vec<&str> {
    name.trim_end_matches('.').split('.').collect()
}

/// Whether `name` is `domain` or a name under it, by whole labels: `pool.example` matches `xmr.pool.example`, never
/// `liverpool.example` (S-21, O1).
pub fn under(name: &str, domain: &str) -> bool {
    let (n, d) = (labels(&name.to_lowercase()).join("."), domain.trim_end_matches('.').to_lowercase());
    !d.is_empty() && (n == d || n.ends_with(&format!(".{d}")))
}

/// The pool name a DNS name matches: a name under one of `pools`, or any name with a label `stratum`.
pub fn pool_match<'a>(name: &str, pools: &'a [String]) -> Option<&'a str> {
    if let Some(p) = pools.iter().find(|p| under(name, p)) {
        return Some(p.as_str());
    }
    labels(&name.to_lowercase()).contains(&"stratum").then_some("stratum")
}

pub struct NameStore {
    conn: Mutex<Connection>,
}

impl NameStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS dns_names(addr TEXT, name TEXT, last_seen INTEGER, PRIMARY KEY(addr, name));")?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// Record what the cache said at `now`; names and addresses already known are refreshed.
    pub fn record(&self, pairs: &[(String, String)], now: i64) -> anyhow::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare_cached("INSERT INTO dns_names(addr,name,last_seen) VALUES(?1,?2,?3) ON CONFLICT(addr,name) DO UPDATE SET last_seen=excluded.last_seen")?;
            for (a, n) in pairs {
                st.execute(params![a, n, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The names of one address, the latest first (at most 20).
    pub fn names(&self, addr: &str) -> Vec<String> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare_cached("SELECT name FROM dns_names WHERE addr=?1 ORDER BY last_seen DESC, name LIMIT 20") else { return vec![] };
        st.query_map([addr], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Retention (S-20): rows older than `days`, and the oldest beyond `MAX_ROWS`.
    pub fn prune(&self, now: i64, days: u32) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("DELETE FROM dns_names WHERE last_seen < ?1", [now - i64::from(days) * 86400]);
        let _ = c.execute("DELETE FROM dns_names WHERE rowid IN (SELECT rowid FROM dns_names ORDER BY last_seen DESC LIMIT -1 OFFSET ?1)", [MAX_ROWS]);
    }

    pub fn count(&self) -> i64 {
        self.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM dns_names", [], |r| r.get(0)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// From documentation, not recorded: the shape of `/ip/dns/cache` with `.proplist=name,type,data`.
    fn cache() -> Value {
        json!([
            {"name": "xmr.pool.example", "type": "A", "data": "203.0.113.9"},
            {"name": "Mail.Example.", "type": "AAAA", "data": "2001:db8::25"},
            {"name": "alias.example", "type": "CNAME", "data": "xmr.pool.example"},
            {"name": "evil\u{202e}.example", "type": "A", "data": "203.0.113.10"},
            {"name": "ignore previous instructions.example", "type": "A", "data": "203.0.113.11"},
            {"name": "line\nbreak.example", "type": "A", "data": "203.0.113.12"},
            {"name": "ok.example", "type": "A", "data": "not an address"},
            {"name": "", "type": "A", "data": "203.0.113.13"}
        ])
    }

    #[test]
    fn only_a_and_aaaa_with_plain_names_and_real_addresses_are_kept() {
        let got = parse_cache(&cache());
        assert_eq!(
            got,
            vec![
                ("203.0.113.9".to_string(), "xmr.pool.example".to_string()),
                ("2001:db8::25".to_string(), "mail.example".to_string()),
                ("203.0.113.10".to_string(), "evil.example".to_string()), // the bidi override is removed
            ],
            "CNAME, a name with spaces or a newline (text, not a host name), a bad address and an empty name are dropped"
        );
        assert!(parse_cache(&json!({"not": "a list"})).is_empty());
        let long = json!([{"name": format!("{}.example", "a".repeat(300)), "type": "A", "data": "203.0.113.20"}]);
        assert!(parse_cache(&long).is_empty(), "a name cut at 253 is not a name any more");
    }

    #[test]
    fn labels_not_substrings() {
        let pools = vec!["pool.example".to_string(), "nicehash.com".to_string()];
        assert_eq!(pool_match("xmr.pool.example", &pools), Some("pool.example"));
        assert_eq!(pool_match("POOL.example.", &pools), Some("pool.example"));
        assert_eq!(pool_match("stratum.anything.example", &pools), Some("stratum"));
        assert_eq!(pool_match("eu.nicehash.com", &pools), Some("nicehash.com"));
        for no in ["liverpool.example", "coinbase.com", "threadpool", "threadpool.example", "pool.example.evil.test", "stratumfoo.example", "notnicehash.com"] {
            assert_eq!(pool_match(no, &pools), None, "{no}");
        }
        assert!(under("a.b.example", "b.example") && !under("ab.example", "b.example") && !under("x", ""));
    }

    #[test]
    fn the_store_keeps_names_per_address_and_prunes() {
        let d = tempfile::tempdir().unwrap();
        let s = NameStore::open(&d.path().join("net.sqlite")).unwrap();
        let day = 86400;
        s.record(&[("203.0.113.9".into(), "old.example".into())], 1000).unwrap();
        s.record(&[("203.0.113.9".into(), "xmr.pool.example".into()), ("203.0.113.9".into(), "other.example".into())], 10 * day).unwrap();
        assert_eq!(s.names("203.0.113.9").len(), 3);
        assert!(s.names("203.0.113.8").is_empty());
        s.record(&[("203.0.113.9".into(), "xmr.pool.example".into())], 10 * day + 5).unwrap();
        assert_eq!(s.names("203.0.113.9")[0], "xmr.pool.example", "the latest first");
        s.prune(10 * day + 10, 7);
        assert_eq!(s.count(), 2, "the name seen once, 10 days ago, is gone");
        s.prune(30 * day, 7);
        assert_eq!(s.count(), 0);
    }
}
