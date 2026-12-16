//! What the read routes and the read-only tools show (docs/specs/network-guard.md sections 11 and 12): cleaned rows, one place, so a
//! tool and a route cannot disagree. Everything here reads; nothing writes to the router or to KAgent's files. Every string that
//! came from the router or the network goes through `clean` (S-21).

use std::net::IpAddr;
use std::time::Duration;

use serde_json::{json, Value};

use super::clean::{line, DNS, HOST, OTHER};
use super::{conns, contain, procs, rates};
use crate::net::Net;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// `GET /api/netguard`: the kill switch and the caps with what is used, whether the router answers, whether the owner's drop rules
/// are there (read only), and the counts.
pub async fn overview(net: &Net) -> Value {
    let cfg = net.guard.config();
    let used = net.guard.registry.as_ref().map(|r| r.counts(now())).unwrap_or_default();
    let router_ok = net.router.configured() && net.router.get("/system/resource").await.is_ok();
    let rules = if router_ok { contain::read(&net.router).await.ok() } else { None };
    let contained = rules.map(|c| c.block);
    let open = net.alerts.list(true, 500);
    let guard = open.iter().filter(|a| a.rule.starts_with("guard-")).count();
    let high = open.iter().filter(|a| a.rule.starts_with("guard-") && a.severity == crate::watch::Severity::High).count();
    json!({
        "blocking": {
            "enabled": cfg.enabled,
            "caps": {"entries": cfg.max_entries.min(super::settings::HARD_MAX_ENTRIES), "perMinute": cfg.per_minute.min(super::settings::HARD_PER_MINUTE), "perHour": cfg.per_hour.min(super::settings::HARD_PER_HOUR)},
            "used": {"entries": used.active, "lastMinute": used.last_minute, "lastHour": used.last_hour},
        },
        "router": {"ok": router_ok},
        "containmentReady": contained,
        "containment": rules.map(|c| json!({"block": c.block, "quarantine": c.quarantine})),
        "pauseUntil": Some(net.guard.pause_until.load(std::sync::atomic::Ordering::SeqCst)).filter(|u| *u > now()),
        "counts": {"devices": net.store.as_ref().map(|s| s.devices().len()).unwrap_or(0), "names": net.guard.names.as_ref().map(|n| n.count()).unwrap_or(0), "openGuardAlerts": guard, "openHighGuardAlerts": high},
    })
}

pub fn devices(net: &Net) -> Value {
    let rows = net.store.as_ref().map(|s| s.devices()).unwrap_or_default();
    let names = net.guard.registry.as_ref().map(|r| r.names()).unwrap_or_default();
    let quarantined: Vec<String> = net.guard.registry.as_ref().map(|r| r.active_rows(now()).into_iter().filter(|b| b.list == super::QUARANTINE_LIST).map(|b| b.target).collect()).unwrap_or_default();
    Value::Array(
        rows.iter()
            .map(|d| {
                let (ip, mac) = (line(d["ip"].as_str().unwrap_or(""), OTHER), line(d["mac"].as_str().unwrap_or(""), OTHER));
                let name = names.get(&mac.to_lowercase()).map(|n| line(n, HOST)).unwrap_or_default();
                json!({"ip": ip, "mac": mac, "hostname": line(d["hostname"].as_str().unwrap_or(""), HOST), "name": name, "quarantined": quarantined.contains(&ip), "firstSeen": d["firstSeen"], "lastSeen": d["lastSeen"]})
            })
            .collect(),
    )
}

/// A device named by an address, a MAC or a host name that is exactly one device.
pub fn resolve(net: &Net, key: &str) -> Result<IpAddr, String> {
    let key = key.trim();
    if let Ok(ip) = key.parse::<IpAddr>() {
        return Ok(ip);
    }
    let rows = net.store.as_ref().map(|s| s.devices()).unwrap_or_default();
    let lower = key.to_lowercase();
    let hits: Vec<&Value> = rows.iter().filter(|d| d["mac"].as_str().is_some_and(|m| m.to_lowercase() == lower) || d["hostname"].as_str().is_some_and(|h| !h.is_empty() && h.to_lowercase() == lower)).collect();
    match hits.as_slice() {
        [one] => one["ip"].as_str().and_then(|i| i.parse().ok()).ok_or_else(|| "that device has no known address yet".to_string()),
        [] => Err(format!("no device is called '{}'; give its IP address or MAC (lan_devices lists them)", line(key, HOST))),
        many => Err(format!("{} devices match '{}'; give the IP address or the MAC", many.len(), line(key, HOST))),
    }
}

/// The first DNS name the router's cache gave for an address, or empty.
pub fn name_of(net: &Net, addr: &str) -> String {
    net.guard.names.as_ref().and_then(|n| n.names(addr).into_iter().next()).map(|n| line(&n, DNS)).unwrap_or_default()
}

/// `GET /api/netguard/connections`: one bounded read of the connection table. With a device, only its connections; if that device is
/// this PC, with the program that owns each one. `limit` is `conns::TIMEOUT` outside the tests.
pub async fn connections(net: &Net, device: Option<&str>, limit: Duration) -> Result<Value, String> {
    let dev = match device.filter(|d| !d.trim().is_empty()) {
        Some(d) => Some(resolve(net, d)?),
        None => None,
    };
    let c = conns::fetch(&net.router, dev, limit).await?;
    let this_pc = dev.is_some_and(|d| net.guard.local().map(|(l, _)| l.contains(&d)).unwrap_or(false));
    let owners = if this_pc { procs::attribute(&net.guard.proc_root.read().unwrap()) } else { Default::default() };
    let rows: Vec<Value> = c
        .rows
        .iter()
        .map(|r| {
            let remote = match dev {
                Some(d) if d.to_string() == r.src => &r.dst,
                Some(_) => &r.src,
                None => &r.dst,
            };
            let owner = owners
                .iter()
                .find(|((l, rem), _)| l.ip().to_string() == r.src && l.port() == r.sport && rem.ip().to_string() == r.dst && rem.port() == r.dport)
                .map(|(_, o)| json!({"pid": o.pid, "name": o.name}));
            let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
            v["name"] = json!(name_of(net, remote));
            v["process"] = owner.unwrap_or(Value::Null);
            v
        })
        .collect();
    Ok(json!({"rows": rows, "total": c.total, "cut": c.cut, "max": conns::MAX_ROWS, "unreadable": c.unreadable, "thisPc": this_pc, "processNote": if this_pc { "programs of other users are not visible without root" } else { "" }}))
}

pub async fn rates(net: &Net) -> Result<Value, String> {
    net.guard.rates.rates(&net.router, rates::GAP).await.map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
}

pub fn names(net: &Net, addr: &str) -> Result<Value, String> {
    let ip: IpAddr = addr.trim().parse().map_err(|_| "addr must be an IP address".to_string())?;
    let list = net.guard.names.as_ref().map(|n| n.names(&ip.to_string())).unwrap_or_default();
    Ok(json!({"addr": ip.to_string(), "names": list.iter().map(|n| line(n, DNS)).collect::<Vec<_>>()}))
}

/// The rows of the Blocks card (section 21.4): the active ones, those that ended in the last 24 hours, and the entries of KAgent's lists
/// that KAgent did not make. `state` tells them apart; every string is cleaned.
pub fn blocks(net: &Net) -> Value {
    let t = now();
    let kind = |list: &str| match list {
        super::QUARANTINE_LIST => "quarantine",
        super::LOCKDOWN_LIST => "lockdown",
        _ => "block",
    };
    let mut out: Vec<Value> = Vec::new();
    if let Some(r) = &net.guard.registry {
        for b in r.active_rows(t) {
            out.push(json!({"id": b.id, "state": "active", "kind": kind(&b.list), "list": line(&b.list, OTHER), "target": line(&b.target, OTHER), "reason": line(&b.reason, OTHER), "by": line(&b.by, HOST), "created": b.created, "expires": b.expires, "secondsLeft": (b.expires - t).max(0)}));
        }
        for (b, ended, why) in r.ended_since(t - 86_400) {
            out.push(json!({"id": b.id, "state": "ended", "kind": kind(&b.list), "list": line(&b.list, OTHER), "target": line(&b.target, OTHER), "reason": line(&b.reason, OTHER), "by": line(&b.by, HOST), "created": b.created, "expires": b.expires, "secondsLeft": 0, "ended": ended, "endReason": line(&why, OTHER)}));
        }
    }
    for e in net.guard.unknown.read().unwrap().iter() {
        out.push(json!({"id": e["id"], "state": "unknown", "kind": kind(e["list"].as_str().unwrap_or("")), "list": e["list"], "target": e["address"], "reason": e["comment"], "by": "not made by KAgent", "created": 0, "expires": 0, "secondsLeft": 0, "timeout": e["timeout"]}));
    }
    Value::Array(out)
}

pub fn lists(net: &Net) -> Value {
    let Some(r) = &net.guard.registry else { return json!({}) };
    let one = |kind: &str| Value::Array(r.entries(kind).iter().map(|(v, n)| json!({"value": line(v, OTHER), "note": line(n, OTHER)})).collect());
    json!({"trusted": one("trusted"), "neverBlock": one("never_block"), "neverQuarantine": one("never_quarantine")})
}

/// Whether an alert is the network's: the guard's, the flow rules', the router's and the LAN's (network-guard.md section 13.2).
pub fn is_network_rule(rule: &str) -> bool {
    ["guard-", "flow-", "router-", "lan-"].iter().any(|p| rule.starts_with(p))
}

/// The guard's and the flow rules' alerts of the last `hours` (1 to 168), newest first.
pub fn threats(net: &Net, hours: i64) -> Vec<Value> {
    let since = chrono::Utc::now() - chrono::Duration::hours(hours.clamp(1, 168));
    net.alerts
        .list(false, 500)
        .into_iter()
        .filter(|a| a.ts >= since && is_network_rule(&a.rule))
        .map(|a| json!({"rule": a.rule, "severity": a.severity, "status": a.status, "time": a.ts.to_rfc3339(), "count": a.count, "title": line(&a.title, OTHER), "evidence": line(&a.evidence.as_str().map(String::from).unwrap_or_else(|| a.evidence.to_string()), OTHER)}))
        .collect()
}
