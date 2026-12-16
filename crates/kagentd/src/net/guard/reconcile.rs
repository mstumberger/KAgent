//! The registry against the router (docs/specs/network-guard.md section 21.4, S-12), at each poll. An entry KAgent made that is no
//! longer on the router ends with the reason; an entry in KAgent's lists that KAgent never made is listed as "not made by KAgent" and
//! left alone, never adopted. A read that fails changes nothing.

use std::collections::HashSet;

use serde_json::{json, Value};

use super::clean::{line, OTHER};
use super::{BLOCK_LIST, LOCKDOWN_LIST, QUARANTINE_LIST};
use crate::net::Net;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Net {
    /// One reconcile. Returns how many rows ended.
    pub async fn reconcile(&self) -> usize {
        let Some(reg) = &self.guard.registry else { return 0 };
        // The rows are taken BEFORE the router is read: a block committed while the request waits is newer than the read and is never
        // judged by it (it would be ended as "gone" although it is on the router).
        let rows = reg.unended();
        let mut on_router: Vec<(String, Value)> = Vec::new();
        for list in [BLOCK_LIST, QUARANTINE_LIST, LOCKDOWN_LIST] {
            match self.router.get_where("/ip/firewall/address-list", &[("list", list)]).await {
                Ok(v) => on_router.extend(v.as_array().into_iter().flatten().filter(|e| e.get("list").and_then(Value::as_str) == Some(list)).map(|e| (list.to_string(), e.clone()))),
                Err(e) => {
                    tracing::debug!("router lists not read, nothing reconciled: {e:#}");
                    return 0;
                }
            }
        }
        let ids: HashSet<&str> = on_router.iter().filter_map(|(_, e)| e.get(".id").and_then(Value::as_str)).collect();
        let t = now();
        let mut ended = 0;
        for row in rows {
            if row.router_id.is_empty() || ids.contains(row.router_id.as_str()) {
                continue;
            }
            let reason = if row.expires <= t { "expired" } else { "gone" };
            if reg.end(&row.id, reason, t).is_ok() {
                ended += 1;
            }
        }
        let known = reg.known_router_ids();
        let unknown: Vec<Value> = on_router
            .iter()
            .filter(|(_, e)| e.get(".id").and_then(Value::as_str).is_some_and(|id| !known.contains(id)))
            .take(200)
            .map(|(list, e)| {
                let s = |k: &str| line(e.get(k).and_then(Value::as_str).unwrap_or(""), OTHER);
                json!({"id": s(".id"), "list": list, "address": s("address"), "timeout": s("timeout"), "comment": s("comment")})
            })
            .collect();
        *self.guard.unknown.write().unwrap() = unknown;
        ended
    }
}
