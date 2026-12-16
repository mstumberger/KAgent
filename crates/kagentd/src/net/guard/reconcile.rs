//! The registry against the router (docs/specs/network-guard.md section 21.4, S-12), at each poll. An entry KAgent made that is no
//! longer on the router ends with the reason; an entry in KAgent's lists that KAgent never made is listed as "not made by KAgent" and
//! left alone, never adopted. A read that fails changes nothing.

use std::collections::HashSet;

use serde_json::{json, Value};

use super::clean::{line, OTHER};
use super::{BLOCK_LIST, LOCKDOWN_LIST, QUARANTINE_LIST};
use crate::net::allow::{LOCKDOWN_ADDRESS6, V4_LISTS, V6_LISTS};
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
            match self.router.get_where(V4_LISTS, &[("list", list)]).await {
                Ok(v) => on_router.extend(v.as_array().into_iter().flatten().filter(|e| e.get("list").and_then(Value::as_str) == Some(list)).map(|e| (list.to_string(), e.clone()))),
                Err(e) => {
                    tracing::debug!("router lists not read, nothing reconciled: {e:#}");
                    return 0;
                }
            }
        }
        // The lockdown's IPv6 half (section 22.7). A router whose IPv6 menu cannot be read: its rows are not judged by this read. The two
        // menus number their entries apart, so an `.id` is looked up in its own menu.
        let on6: Option<Vec<Value>> = self.router.get_where(V6_LISTS, &[("list", LOCKDOWN_LIST)]).await.ok().map(|v| v.as_array().into_iter().flatten().filter(|e| e.get("list").and_then(Value::as_str) == Some(LOCKDOWN_LIST)).cloned().collect());
        self.adopt_failed(reg, &on_router, on6.as_deref());
        let ids: HashSet<&str> = on_router.iter().filter_map(|(_, e)| e.get(".id").and_then(Value::as_str)).collect();
        let ids6: HashSet<&str> = on6.iter().flatten().filter_map(|e| e.get(".id").and_then(Value::as_str)).collect();
        let t = now();
        let mut ended = 0;
        for row in rows {
            let six = row.list == LOCKDOWN_LIST && row.target == LOCKDOWN_ADDRESS6;
            let there = if six { on6.is_none() || ids6.contains(row.router_id.as_str()) } else { ids.contains(row.router_id.as_str()) };
            if row.router_id.is_empty() || there {
                continue;
            }
            let reason = if row.expires <= t { "expired" } else { "gone" };
            if reg.end(&row.id, reason, t).is_ok() {
                ended += 1;
            }
        }
        on_router.extend(on6.into_iter().flatten().map(|e| (format!("{LOCKDOWN_LIST} (IPv6)"), e)));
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

    /// A lockdown write the router applied although it answered with an error, while the lookup after it failed too, left an entry
    /// that no row names. Such an entry in `kagent-lockdown` with exactly the row's target and KAgent's own comment, that no row has
    /// ever named, is taken over by that failed row, so End now removes it. Nothing else is ever adopted.
    fn adopt_failed(&self, reg: &super::registry::Registry, on4: &[(String, Value)], on6: Option<&[Value]>) {
        let failed = reg.failed(LOCKDOWN_LIST, now());
        if failed.is_empty() {
            return;
        }
        let known = reg.known_router_ids();
        let v4 = on4.iter().filter(|(l, _)| l == LOCKDOWN_LIST).map(|(_, e)| e);
        let mut taken: HashSet<String> = HashSet::new();
        for (six, e) in v4.map(|e| (false, e)).chain(on6.into_iter().flatten().map(|e| (true, e))) {
            let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
            let id = s(".id");
            if id.is_empty() || known.contains(id) || !s("comment").starts_with("kagent: ") {
                continue;
            }
            let row = failed.iter().find(|r| (r.target == LOCKDOWN_ADDRESS6) == six && r.target == s("address") && r.reason == s("comment") && !taken.contains(&r.id));
            if let Some(r) = row {
                if reg.adopt(&r.id, id) {
                    tracing::info!("network guard: the lockdown entry {} was applied by the router after a failed answer; taken over", r.target);
                    taken.insert(r.id.clone());
                }
            }
        }
    }
}
