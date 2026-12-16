//! The read-only tools of the group `network` (docs/specs/network-guard.md section 11): `network_now`, `network_threats`,
//! `network_device`, `network_blocks`. Every result starts with the fence line and every string is cleaned (S-21). The group is
//! enforced at execution by the loop (`Agent::tool_enabled`): a tool of a group the owner switched off is refused.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use kagent_core::tool::{CallAssessment, Tool, ToolContext, ToolContract, ToolOutput};

use super::clean::{fenced, line, OTHER};
use super::{conns, view};
use crate::net::Net;

pub struct NetworkTool {
    contract: ToolContract,
    net: Arc<Net>,
}

pub fn all(net: Arc<Net>) -> Vec<Arc<dyn Tool>> {
    let mk = |name: &str, desc: &str, schema: Value| Arc::new(NetworkTool { contract: ToolContract::read_only(name, desc, schema), net: net.clone() }) as Arc<dyn Tool>;
    vec![
        mk("network_now", "What is on the home network right now: the router's live connections (at most 5000), per device, or one device's connections with the name of the far end and, for this PC, the program. Read only.", json!({"type":"object","properties":{"device":{"type":"string","description":"IP, MAC or host name of one device; omit for all"}}})),
        mk("network_threats", "Network alerts of the guard (mining ports and pools, large uploads to new places, traffic to blocked addresses, new devices, scans) in the last hours. Read only.", json!({"type":"object","properties":{"hours":{"type":"integer","description":"default 24, at most 168"}}})),
        mk("network_device", "One device on the LAN: address, MAC, host name, first and last seen, its top destinations in the last hour with DNS names, and its alerts. Read only.", json!({"type":"object","required":["device"],"properties":{"device":{"type":"string","description":"IP, MAC or a host name that is exactly one device"}}})),
        mk("network_blocks", "The blocks KAgent made at the router: target, reason, who, time left, and how many of the caps are used. Read only; blocking itself is router_block_ip.", json!({"type":"object","properties":{}})),
    ]
}

fn mib(b: u64) -> String {
    format!("{:.1} MiB", b as f64 / 1_048_576.0)
}

fn secs(s: i64) -> String {
    super::limits::render(s.max(0) as u64)
}

#[async_trait]
impl Tool for NetworkTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let who = input.get("device").and_then(Value::as_str).unwrap_or("");
        let summary = format!("{} {}", self.contract.name, line(who, 60)).trim().to_string();
        CallAssessment::from_contract(&self.contract, summary.clone(), summary)
    }
    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let net = &self.net;
        let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let out = match self.contract.name.as_str() {
            "network_now" => now(net, &text("device")).await,
            "network_threats" => {
                let hours = input.get("hours").and_then(Value::as_i64).unwrap_or(24);
                let rows: Vec<String> = view::threats(net, hours).iter().map(|a| format!("{} {} {} x{}: {} | {}", a["time"].as_str().unwrap_or(""), a["severity"].as_str().unwrap_or(""), a["rule"].as_str().unwrap_or(""), a["count"], a["title"].as_str().unwrap_or(""), a["evidence"].as_str().unwrap_or(""))).collect();
                Ok(if rows.is_empty() { vec!["no network alerts in that time".to_string()] } else { rows })
            }
            "network_device" => device(net, &text("device")),
            "network_blocks" => Ok(blocks(net)),
            other => Err(format!("unknown network tool {other}")),
        };
        Ok(match out {
            Ok(rows) => ToolOutput::ok(fenced(&rows)),
            Err(why) => ToolOutput::error(line(&why, 400)),
        })
    }
}

async fn now(net: &Net, device: &str) -> Result<Vec<String>, String> {
    let v = view::connections(net, Some(device), conns::TIMEOUT).await?;
    let rows = v["rows"].as_array().cloned().unwrap_or_default();
    let (total, cut) = (v["total"].as_u64().unwrap_or(0), v["cut"].as_bool().unwrap_or(false));
    let mut out = vec![format!("{total} connections{}", if cut { format!(", cut: only the first {} are shown", rows.len()) } else { String::new() })];
    if !device.trim().is_empty() {
        for r in rows.iter().take(60) {
            let owner = r["process"]["name"].as_str().map(|n| format!(" program {n} (pid {})", r["process"]["pid"])).unwrap_or_default();
            let name = r["name"].as_str().filter(|n| !n.is_empty()).map(|n| format!(" ({n})")).unwrap_or_default();
            out.push(format!("{}:{} -> {}:{}{name} {} {} sent {} received{owner}", r["src"].as_str().unwrap_or(""), r["sport"], r["dst"].as_str().unwrap_or(""), r["dport"], r["proto"].as_str().unwrap_or(""), mib(r["origBytes"].as_u64().unwrap_or(0)), mib(r["replBytes"].as_u64().unwrap_or(0))));
        }
        if rows.len() > 60 {
            out.push(format!("... {} more not listed", rows.len() - 60));
        }
        if let Some(n) = v["processNote"].as_str().filter(|n| !n.is_empty()) {
            out.push(n.to_string());
        }
        return Ok(out);
    }
    // All devices: the connections per LAN address (the originator), the most active first.
    let hosts: BTreeMap<String, String> = view::devices(net).as_array().into_iter().flatten().map(|d| (d["ip"].as_str().unwrap_or("").to_string(), d["hostname"].as_str().unwrap_or("").to_string())).collect();
    let mut per: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for r in &rows {
        let src = r["src"].as_str().unwrap_or("").to_string();
        if hosts.contains_key(&src) {
            let e = per.entry(src).or_default();
            e.0 += 1;
            e.1 += r["origBytes"].as_u64().unwrap_or(0) + r["replBytes"].as_u64().unwrap_or(0);
        }
    }
    let mut per: Vec<_> = per.into_iter().collect();
    per.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(&b.0)));
    for (ip, (n, bytes)) in per.iter().take(30) {
        out.push(format!("{ip} {} {n} connections, {}", hosts.get(ip).map(String::as_str).unwrap_or(""), mib(*bytes)));
    }
    Ok(out)
}

fn device(net: &Net, key: &str) -> Result<Vec<String>, String> {
    let ip = view::resolve(net, key)?.to_string();
    let rec = view::devices(net).as_array().into_iter().flatten().find(|d| d["ip"] == ip.as_str()).cloned();
    let mut out = match rec {
        Some(d) => vec![format!("{ip} {} {} first seen {} last seen {}", d["mac"].as_str().unwrap_or(""), d["hostname"].as_str().unwrap_or(""), ts(&d["firstSeen"]), ts(&d["lastSeen"]))],
        None => vec![format!("{ip} is not in the device list (no lease or ARP entry seen)")],
    };
    if let Some(store) = &net.store {
        let since = (chrono::Utc::now().timestamp() - 3600) / crate::net::BUCKET * crate::net::BUCKET;
        let top = store.top(Some(&ip), since);
        out.push(format!("top destinations in the last hour: {}", if top.is_empty() { "no flow data".to_string() } else { top.len().to_string() }));
        for r in top.iter().take(15) {
            let remote = r["remote"].as_str().unwrap_or("");
            let name = view::name_of(net, remote);
            let name = if name.is_empty() { String::new() } else { format!(" ({name})") };
            out.push(format!("{remote}:{}{name} proto {} {}", r["port"], r["proto"], mib(r["bytes"].as_u64().unwrap_or(0))));
        }
    }
    let alerts: Vec<String> = view::threats(net, 168).iter().filter(|a| a["title"].as_str().is_some_and(|t| t.contains(&ip)) || a["evidence"].as_str().is_some_and(|t| t.contains(&ip))).take(10).map(|a| format!("alert {} {}: {}", a["severity"].as_str().unwrap_or(""), a["rule"].as_str().unwrap_or(""), a["title"].as_str().unwrap_or(""))).collect();
    out.extend(alerts);
    Ok(out)
}

fn ts(v: &Value) -> String {
    v.as_i64().and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn blocks(net: &Net) -> Vec<String> {
    let all = view::blocks(net);
    let all = all.as_array().cloned().unwrap_or_default();
    let unknown = all.iter().filter(|b| b["state"] == "unknown").count();
    let rows: Vec<Value> = all.into_iter().filter(|b| b["state"] == "active").collect();
    let cfg = net.guard.config();
    let used = net.guard.registry.as_ref().map(|r| r.counts(chrono::Utc::now().timestamp())).unwrap_or_default();
    let mut out = vec![format!("blocking {}; {} of {} entries used, {} of {} in the last hour", if cfg.enabled { "is on" } else { "is switched off by the owner" }, used.active, cfg.max_entries, used.last_hour, cfg.per_hour)];
    for b in &rows {
        out.push(format!("{} {} for {} more ({}, by {})", line(b["list"].as_str().unwrap_or(""), OTHER), b["target"].as_str().unwrap_or(""), secs(b["secondsLeft"].as_i64().unwrap_or(0)), b["reason"].as_str().unwrap_or(""), b["by"].as_str().unwrap_or("")));
    }
    if rows.is_empty() {
        out.push("no active KAgent blocks".into());
    }
    if unknown > 0 {
        out.push(format!("{unknown} entries in KAgent's lists were not made by KAgent; they are left alone"));
    }
    out
}
