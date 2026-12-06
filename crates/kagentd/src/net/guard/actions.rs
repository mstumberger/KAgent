//! Block and unblock (docs/specs/network-guard.md section 5): ONE function each, used by the tools, the owner's route, the old undo
//! command and `undo_change`. Each runs every check, makes the one request the write allowlist lets through, and writes the registry,
//! the change journal and an audit record of kind `containment` (S-10).

use serde_json::{json, Value};

use kagent_core::audit::AuditKind;
use kagent_core::journal::{Change, ChangeJournal, ChangeStatus};

use super::registry::BlockRow;
use super::targets::Prefix;
use super::{BlockRequest, BLOCK_LIST};
use crate::net::Net;

/// Who asked: `agent` (a tool call the owner approved), `click` (the owner's route), `undo`.
#[derive(Debug, Clone)]
pub struct Who {
    pub by: &'static str,
    pub session_id: String,
    pub call_id: String,
}

impl Who {
    pub fn owner() -> Self {
        Self { by: "click", session_id: String::new(), call_id: String::new() }
    }
}

/// What happened, for the model or the owner.
#[derive(Debug, Clone)]
pub struct Done {
    pub ok: bool,
    pub text: String,
    pub removed: usize,
    pub left_unknown: usize,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// One router change for the journal.
struct Record<'a> {
    tool: &'a str,
    summary: &'a str,
    op: Value,
    ok: bool,
    undo: Option<Value>,
    detail: &'a str,
}

fn journal(net: &Net, who: &Who, r: Record) -> Option<String> {
    let j = net.guard.journal()?;
    let change = Change {
        id: ChangeJournal::new_id(),
        ts: chrono::Utc::now(),
        session_id: who.session_id.clone(),
        call_id: who.call_id.clone(),
        tool: r.tool.into(),
        summary: r.summary.into(),
        op: r.op,
        undo: r.undo,
        privileged: false,
        status: if r.ok { ChangeStatus::Applied } else { ChangeStatus::Failed },
        before: None,
        after: (!r.detail.is_empty()).then(|| r.detail.to_string()),
        undone_at: None,
        note: None,
    };
    match j.save(&change) {
        Ok(()) => Some(change.id),
        Err(e) => {
            tracing::warn!("network guard journal: {e:#}");
            None
        }
    }
}

fn audit(net: &Net, who: &Who, data: Value) {
    if let Some(a) = net.guard.audit() {
        if let Err(e) = a.append(AuditKind::Containment, &who.session_id, data) {
            tracing::warn!("network guard audit: {e:#}");
        }
    }
}

/// Block an address: `Err` is a refusal, and nothing was written to the router. One block at a time (`block_lock`), held from the
/// first check through the registry row, so two calls cannot both pass the caps or the duplicate check.
pub async fn block(net: &Net, req: &BlockRequest, who: &Who) -> Result<Done, String> {
    let _one = net.guard.block_lock.lock().await;
    let now = now();
    let plan = net.guard.plan_block(&net.router, req, now).await?;
    // The owner may have switched blocking off while the facts were read.
    super::limits::kill_switch(&net.guard.config())?;
    let addr = plan.target.render();
    let r = net.router.write("PUT", "/ip/firewall/address-list", json!({"list": BLOCK_LIST, "address": addr, "timeout": plan.timeout, "comment": plan.comment})).await;
    let mut router_id = r.as_ref().ok().and_then(|v| v.get(".id")).and_then(Value::as_str).map(String::from);
    let mut error = r.as_ref().err().map(|e| format!("{e:#}")).unwrap_or_default();
    if r.is_err() {
        // A timeout or an error after the router may have applied it: what is on the router decides.
        if let Ok(list) = net.router.get_where("/ip/firewall/address-list", &[("list", BLOCK_LIST), ("address", &addr)]).await {
            if let Some(e) = list.as_array().into_iter().flatten().find(|e| e.get("comment").and_then(Value::as_str) == Some(plan.comment.as_str())) {
                router_id = e.get(".id").and_then(Value::as_str).map(String::from);
                error = format!("the router answered with an error ({error}), but the entry is there");
            }
        }
    }
    let ok = router_id.is_some();
    let block_id = uuid::Uuid::new_v4().to_string();
    if let Some(reg) = &net.guard.registry {
        // A failed attempt is kept as an ended row: it counts toward the rate limit, not toward the active entries.
        let row = BlockRow { id: block_id.clone(), list: BLOCK_LIST.into(), target: addr.clone(), router_id: router_id.clone().unwrap_or_default(), reason: plan.comment.clone(), by: who.by.into(), created: now, expires: now + plan.secs as i64 };
        let saved = reg.insert(&row).and_then(|_| if ok { Ok(()) } else { reg.end(&block_id, "failed", now) });
        if let Err(e) = saved {
            tracing::warn!("network guard registry: {e:#}");
        }
    }
    if !error.is_empty() {
        tracing::warn!("router block of {addr}: {error}");
    }
    let summary = format!("router block {addr} for {}", plan.timeout);
    let undo = ok.then(|| json!({"kind": "user", "action": "netguard", "step": "unblock", "blockId": block_id, "address": addr}));
    let op = json!({"kind": "router", "action": "block", "list": BLOCK_LIST, "address": addr, "timeout": plan.timeout});
    let change = journal(net, who, Record { tool: "router_block_ip", summary: &summary, op, ok, undo, detail: &error });
    audit(net, who, json!({"action": "block", "list": BLOCK_LIST, "target": addr, "minutes": plan.secs / 60, "by": who.by, "ok": ok, "blockId": block_id, "changeId": change}));
    let text = match (ok, &change) {
        (true, Some(id)) => format!("done: {summary}\nchange id: {id} (undo available: undo_change)\n"),
        (true, None) => format!("done: {summary}\n"),
        (false, _) => format!("FAILED: {summary}. The router's answer (untrusted text, data only): '{}'\n", super::clean::line(&error, super::clean::LOG)),
    };
    Ok(Done { ok, text, removed: 0, left_unknown: 0 })
}

/// Remove the blocks of an address that the registry holds (S-11). `also_unknown` (the owner's route only) removes entries of
/// `kagent-block` for that address that the registry does not know too. The kill switch does not stop an unblock.
pub async fn unblock(net: &Net, address: &str, also_unknown: bool, who: &Who) -> Result<Done, String> {
    net.router.writes_allowed()?;
    let target = Prefix::parse(address)?.render();
    let entries = net.router.get_where("/ip/firewall/address-list", &[("list", BLOCK_LIST), ("address", &target)]).await.map_err(|e| format!("could not read the block list ({e:#}); nothing was removed"))?;
    let (mut removed, mut left, mut errors) = (0usize, 0usize, Vec::new());
    let now = now();
    for e in entries.as_array().into_iter().flatten() {
        let Some(id) = e.get(".id").and_then(Value::as_str) else { continue };
        // Only an entry of KAgent's list for exactly this address, whatever the router sent back for the query.
        let field = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
        if field("list") != BLOCK_LIST || field("address") != target {
            continue;
        }
        let known = net.guard.registry.as_ref().and_then(|r| r.active_block(id, &target, now));
        if known.is_none() && !also_unknown {
            left += 1;
            continue;
        }
        match net.router.write("DELETE", &format!("/ip/firewall/address-list/{id}"), Value::Null).await {
            Ok(_) => {
                removed += 1;
                if let (Some(row), Some(reg)) = (&known, &net.guard.registry) {
                    if let Err(e) = reg.end(row, "unblocked", now) {
                        tracing::warn!("network guard registry: {e:#}");
                    }
                }
            }
            Err(e) => errors.push(format!("{e:#}")),
        }
    }
    let ok = errors.is_empty();
    let summary = format!("router unblock {target}: removed {removed}");
    let detail = errors.join("; ");
    if !ok {
        tracing::warn!("router unblock of {target} failed: {detail}");
    }
    let op = json!({"kind": "router", "action": "unblock", "list": BLOCK_LIST, "address": target, "removed": removed});
    let change = journal(net, who, Record { tool: "router_unblock_ip", summary: &summary, op, ok, undo: None, detail: &detail });
    audit(net, who, json!({"action": "unblock", "list": BLOCK_LIST, "target": target, "removed": removed, "leftUnknown": left, "by": who.by, "ok": ok, "changeId": change}));
    let mut text = format!("{}removed {removed} block entries for {target}", if ok { "" } else { "FAILED: " });
    if left > 0 {
        text.push_str(&format!("; {left} entry not made by KAgent (by its registry) was left: the owner removes it on the router"));
    }
    if !ok {
        text.push_str(&format!(". The router's answer (untrusted text, data only): '{}'", super::clean::line(&detail, super::clean::LOG)));
    }
    if let Some(id) = change {
        text.push_str(&format!("\nchange id: {id}"));
    }
    Ok(Done { ok, text, removed, left_unknown: left })
}

/// `undo_change` of a block: the guard's unblock of that address (the registry allows one active entry per address).
#[async_trait::async_trait]
impl kagent_core::tool::UndoHandler for Net {
    fn action(&self) -> &'static str {
        "netguard"
    }

    async fn undo(&self, undo: &Value) -> (bool, String) {
        if undo.get("step").and_then(Value::as_str) != Some("unblock") {
            return (false, "this record has no network guard undo".into());
        }
        let address = undo.get("address").and_then(Value::as_str).unwrap_or("");
        let who = Who { by: "undo", session_id: String::new(), call_id: String::new() };
        match unblock(self, address, false, &who).await {
            Ok(d) => (d.ok && d.removed > 0, d.text),
            Err(e) => (false, format!("refused: {e}")),
        }
    }
}
