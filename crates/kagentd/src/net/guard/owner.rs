//! What only the owner does besides block and quarantine (docs/specs/network-guard.md section 21): edit the lists, name a device,
//! pause the detection, dry-run an action for the confirm sheet, and read the addresses an alert is about. No tool reaches any of this
//! (S-26, S-31); the routes in `http_owner.rs` call it behind the owner's token.

use std::sync::atomic::Ordering;

use serde_json::{json, Value};

use kagent_core::audit::AuditKind;

use super::clean::{line, HOST, OTHER};
use super::targets::Prefix;
use super::{contain, quarantine, view, BlockRequest, Guard, BLOCK_LIST, QUARANTINE_LIST};
use crate::net::Net;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub const KINDS: [&str; 3] = ["trusted", "never_block", "never_quarantine"];
const MAX_VALUES: usize = 500;
pub const MAX_PAUSE_MINUTES: i64 = 480;

impl Guard {
    pub fn paused(&self, now: i64) -> bool {
        self.pause_until.load(Ordering::SeqCst) > now
    }
}

/// Pause the detection rules for 1 to 480 minutes (S-08). It never touches the router. 0 minutes ends the pause.
pub fn pause(net: &Net, minutes: i64) -> Result<i64, String> {
    pause_by(net, minutes, "click")
}

/// `pause`, recorded as done by `by` (`click`, or `agent` for the `guard_pause` tool).
pub fn pause_by(net: &Net, minutes: i64, by: &str) -> Result<i64, String> {
    if !(0..=MAX_PAUSE_MINUTES).contains(&minutes) {
        return Err(format!("the pause is 1 to {MAX_PAUSE_MINUTES} minutes"));
    }
    let until = if minutes == 0 { 0 } else { now() + minutes * 60 };
    net.guard.pause_until.store(until, Ordering::SeqCst);
    audit(net, json!({"action": "pause", "minutes": minutes, "by": by}));
    Ok(until)
}

fn audit(net: &Net, data: Value) {
    if let Some(a) = net.guard.audit() {
        if let Err(e) = a.append(AuditKind::Containment, "", data) {
            tracing::warn!("network guard audit: {e:#}");
        }
    }
}

/// Why a list was not changed.
#[derive(Debug)]
pub enum ListError {
    Refused(String),
    /// An active block or quarantine overlaps the value: the owner unblocks first (O17).
    UnblockFirst(Vec<String>),
}

fn check_kind(kind: &str) -> Result<(), ListError> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(ListError::Refused(format!("the lists are trusted, never_block and never_quarantine, not '{}'", line(kind, 40))))
    }
}

/// A value of a list, normalised: an IPv4 address or prefix; for `trusted` also a DNS name.
fn value_of(kind: &str, raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    match Prefix::parse(raw) {
        Ok(p) => Ok(p.render()),
        Err(_) if kind == "trusted" && super::settings::valid_name(&raw.to_lowercase()) => Ok(raw.to_lowercase()),
        Err(e) if kind == "trusted" => Err(format!("'{}' is not an IPv4 address, a prefix or a DNS name ({e})", line(raw, 60))),
        Err(e) => Err(e),
    }
}

fn note_of(raw: &str) -> String {
    line(raw, 120)
}

/// Active blocks and quarantines that the value overlaps: the targets, for the message.
fn overlapping(net: &Net, kind: &str, value: &str) -> Vec<String> {
    // Trusted overlaps both lists; a never-block entry only a block, a never-quarantine entry only a quarantine.
    let (Some(reg), Ok(p)) = (&net.guard.registry, Prefix::parse(value)) else { return vec![] };
    reg.active_rows(now())
        .into_iter()
        .filter(|r| match kind {
            "never_block" => r.list == BLOCK_LIST,
            "never_quarantine" => r.list == QUARANTINE_LIST,
            _ => true,
        })
        .filter(|r| Prefix::parse(&r.target).is_ok_and(|t| t.overlaps(&p)))
        .map(|r| r.target)
        .collect()
}

fn changed(net: &Net, kind: &str, what: &str, value: &str) {
    audit(net, json!({"action": "list", "kind": kind, "change": what, "value": line(value, 80), "by": "click"}));
}

/// Adds one value (or changes its note).
pub fn list_add(net: &Net, kind: &str, value: &str, note: &str) -> Result<String, ListError> {
    check_kind(kind)?;
    let value = value_of(kind, value).map_err(ListError::Refused)?;
    let Some(reg) = &net.guard.registry else { return Err(ListError::Refused("the guard's registry cannot be opened".into())) };
    if reg.list(kind).len() >= MAX_VALUES && !reg.list(kind).contains(&value) {
        return Err(ListError::Refused(format!("a list holds at most {MAX_VALUES} values")));
    }
    let hit = overlapping(net, kind, &value);
    if !hit.is_empty() {
        return Err(ListError::UnblockFirst(hit));
    }
    reg.add_entry(kind, &value, &note_of(note), now()).map_err(|e| ListError::Refused(format!("{e:#}")))?;
    changed(net, kind, "add", &value);
    Ok(value)
}

pub fn list_remove(net: &Net, kind: &str, value: &str) -> Result<(), ListError> {
    check_kind(kind)?;
    let value = value_of(kind, value).map_err(ListError::Refused)?;
    let Some(reg) = &net.guard.registry else { return Err(ListError::Refused("the guard's registry cannot be opened".into())) };
    reg.remove_entry(kind, &value).map_err(|e| ListError::Refused(format!("{e:#}")))?;
    changed(net, kind, "remove", &value);
    Ok(())
}

/// Replaces a list. Values the list already has stay; a NEW value that overlaps an active block asks to unblock first.
pub fn list_replace(net: &Net, kind: &str, values: &[(String, String)]) -> Result<usize, ListError> {
    check_kind(kind)?;
    if values.len() > MAX_VALUES {
        return Err(ListError::Refused(format!("a list holds at most {MAX_VALUES} values")));
    }
    let Some(reg) = &net.guard.registry else { return Err(ListError::Refused("the guard's registry cannot be opened".into())) };
    let have = reg.list(kind);
    let mut clean = Vec::new();
    let mut blocking = Vec::new();
    for (v, n) in values {
        let v = value_of(kind, v).map_err(ListError::Refused)?;
        if !have.contains(&v) {
            blocking.extend(overlapping(net, kind, &v));
        }
        clean.push((v, note_of(n)));
    }
    if !blocking.is_empty() {
        return Err(ListError::UnblockFirst(blocking));
    }
    reg.replace_list(kind, &clean, now()).map_err(|e| ListError::Refused(format!("{e:#}")))?;
    audit(net, json!({"action": "list", "kind": kind, "change": "replace", "count": clean.len(), "by": "click"}));
    Ok(clean.len())
}

/// The owner's name for a device (its MAC): at most 40 characters, cleaned; empty clears it.
pub fn name_device(net: &Net, mac: &str, name: &str) -> Result<String, String> {
    let mac = mac.trim().to_lowercase();
    if mac.len() != 17 || !mac.chars().all(|c| c.is_ascii_hexdigit() || c == ':') {
        return Err("a device is named by its MAC address like aa:bb:cc:00:00:01".into());
    }
    let name = line(name, 40);
    let Some(reg) = &net.guard.registry else { return Err("the guard's registry cannot be opened".into()) };
    reg.set_name(&mac, &name, now()).map_err(|e| format!("{e:#}"))?;
    Ok(name)
}

/// What an alert is about: the LAN device and the far address, read from the evidence line `<device> -> <remote>[:port] ...` (the
/// rules of section 10 and the flow rules write it so), the key `leak:<addr>`, or a bare address.
pub fn alert_targets(net: &Net, id: &str) -> Option<Value> {
    let a = net.alerts.get(id)?;
    // The evidence is text, or a list of `{kind, text}` lines (the alert store's shape).
    let text = match &a.evidence {
        Value::String(s) => s.clone(),
        Value::Array(rows) => rows.iter().filter_map(|r| r.get("text").and_then(Value::as_str).or_else(|| r.as_str())).collect::<Vec<_>>().join(" "),
        other => other.to_string(),
    };
    let mut parts = text.split_whitespace();
    let first = parts.next().unwrap_or("");
    let addr = |t: &str| {
        let t = t.trim_matches(|c: char| !c.is_ascii_hexdigit() && c != '.' && c != '/');
        let host = t.split(':').next().unwrap_or(t);
        Prefix::parse(host).ok().map(|p| p.render())
    };
    let (mut device, mut remote) = (None, None);
    if a.dedupe_key.starts_with("leak:") {
        remote = addr(&a.dedupe_key["leak:".len()..]);
    }
    if let Some(d) = addr(first) {
        if Prefix::parse(&d).is_ok_and(|p| crate::net::flows::is_lan(&p.addr)) {
            device = Some(d);
        } else {
            remote = remote.or(Some(d));
        }
    }
    if let Some(i) = text.find("->") {
        if let Some(r) = text[i + 2..].split_whitespace().next().and_then(addr) {
            remote = Some(r);
        }
    }
    let remote = remote.filter(|r| Prefix::parse(r).is_ok_and(|p| !crate::net::flows::is_lan(&p.addr)));
    let name = device.as_deref().map(|d| view::devices(net).as_array().into_iter().flatten().find(|x| x["ip"] == d).map(|x| x["name"].as_str().filter(|n| !n.is_empty()).unwrap_or_else(|| x["hostname"].as_str().unwrap_or("")).to_string()).unwrap_or_default());
    Some(json!({"device": device, "remote": remote, "deviceName": name.map(|n| line(&n, HOST)), "rule": line(&a.rule, OTHER)}))
}

/// The checks of a block, without the write: for the confirm sheet. `Err` is the reason.
pub async fn dry_block(net: &Net, req: &BlockRequest) -> Result<Value, String> {
    let plan = net.guard.plan_block(&net.router, req, now()).await?;
    Ok(plan_json(net, &plan, BLOCK_LIST).await)
}

pub async fn dry_quarantine(net: &Net, device: &str, req: &BlockRequest) -> Result<Value, String> {
    let ip = quarantine::resolve(net, device)?;
    let plan = net.guard.plan_quarantine(&net.router, ip, req, now()).await?;
    Ok(plan_json(net, &plan, QUARANTINE_LIST).await)
}

async fn plan_json(net: &Net, plan: &super::Plan, list: &str) -> Value {
    json!({"ok": true, "target": plan.target.render(), "list": list, "timeout": plan.timeout, "until": now() + plan.secs as i64, "comment": plan.comment, "containment": containment(net, list).await})
}

/// Whether the owner's drop rule for the list is on the router: `true`, `false`, or `null` when the rules could not be read.
pub async fn containment(net: &Net, list: &str) -> Option<bool> {
    let c = contain::read(&net.router).await.ok()?;
    Some(if list == QUARANTINE_LIST { c.quarantine } else { c.block })
}
