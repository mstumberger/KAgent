//! Block and unblock (docs/specs/network-guard.md section 5): ONE function each, used by the tools, the owner's route, the old undo
//! command and `undo_change`. Each runs every check, makes the one request the write allowlist lets through, and writes the registry,
//! the change journal and an audit record of kind `containment` (S-10).

use serde_json::{json, Value};

use kagent_core::audit::AuditKind;
use kagent_core::journal::{Change, ChangeJournal, ChangeStatus};
use kagent_core::tool::UndoOutcome;

use super::registry::BlockRow;
use super::targets::Prefix;
use super::{BlockRequest, Plan, BLOCK_LIST, LOCKDOWN_LIST, QUARANTINE_LIST};
use crate::net::allow::{LOCKDOWN_ADDRESS6, V4_LISTS, V6_LISTS};
use crate::net::Net;

/// What differs between a block and a quarantine: the router's list, the tools the journal names, the words, and the undo step.
pub struct Kind {
    pub list: &'static str,
    /// The router's menu of the list: IPv4, or IPv6 for the lockdown's second half.
    pub path: &'static str,
    pub tool_do: &'static str,
    pub tool_undo: &'static str,
    pub verb: &'static str,
    pub undo_verb: &'static str,
    pub step: &'static str,
    pub noun: &'static str,
}

pub const BLOCK: Kind = Kind { list: BLOCK_LIST, path: V4_LISTS, tool_do: "router_block_ip", tool_undo: "router_unblock_ip", verb: "block", undo_verb: "unblock", step: "unblock", noun: "block" };
pub const QUARANTINE: Kind = Kind { list: QUARANTINE_LIST, path: V4_LISTS, tool_do: "network_quarantine", tool_undo: "network_release", verb: "quarantine", undo_verb: "release", step: "release", noun: "quarantine" };
/// The lockdown (section 22): the journal's names are not tools; no tool starts a lockdown.
pub const LOCKDOWN: Kind = Kind { list: LOCKDOWN_LIST, path: V4_LISTS, tool_do: "network_lockdown", tool_undo: "network_lockdown_end", verb: "lockdown", undo_verb: "lockdown end", step: "end", noun: "lockdown" };
/// The lockdown's IPv6 half: the same list name in the IPv6 menu, with the one entry `::/0`.
pub const LOCKDOWN6: Kind = Kind { list: LOCKDOWN_LIST, path: V6_LISTS, tool_do: "network_lockdown", tool_undo: "network_lockdown_end", verb: "lockdown", undo_verb: "lockdown end", step: "end", noun: "lockdown" };

const KINDS: [&Kind; 4] = [&BLOCK, &QUARANTINE, &LOCKDOWN, &LOCKDOWN6];

/// The kind of a registry row: its list, and for the lockdown the family of its target.
pub fn kind_of(list: &str, target: &str) -> Option<&'static Kind> {
    KINDS.into_iter().find(|k| k.list == list && (k.path == V6_LISTS) == (target == LOCKDOWN_ADDRESS6))
}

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
#[derive(Default)]
pub struct Done {
    pub ok: bool,
    pub text: String,
    pub removed: usize,
    pub left_unknown: usize,
    /// The registry id of a new entry, and when it ends (a block or quarantine).
    pub block_id: String,
    pub until: i64,
    /// A lockdown: its IPv6 half is on too.
    pub v6: bool,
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

/// A router change that is not an address-list entry (the DNS sessions of the sniffer, section 23): the journal (no undo) and an audit
/// record of kind `containment`.
pub(super) fn note(net: &Net, who: &Who, tool: &str, summary: &str, op: Value, ok: bool, detail: &str) -> Option<String> {
    let change = journal(net, who, Record { tool, summary, op: op.clone(), ok, undo: None, detail });
    let mut data = op;
    data["by"] = json!(who.by);
    data["ok"] = json!(ok);
    data["changeId"] = json!(change);
    audit(net, who, data);
    change
}

/// Block an address: `Err` is a refusal, and nothing was written to the router. One block at a time (`block_lock`), held from the
/// first check through the registry row, so two calls cannot both pass the caps or the duplicate check.
pub async fn block(net: &Net, req: &BlockRequest, who: &Who) -> Result<Done, String> {
    let _one = net.guard.block_lock.lock().await;
    let now = now();
    let plan = net.guard.plan_block(&net.router, req, now).await?;
    // The owner may have switched blocking off while the facts were read.
    super::limits::kill_switch(&net.guard.config())?;
    Ok(commit(net, &plan, req, &BLOCK, who, now).await)
}

/// Steps 8 and 9 of section 5.1 for a block or a quarantine: the PUT, then the registry row, the journal and the audit record. The
/// caller holds `block_lock` and has made every check.
pub(super) async fn commit(net: &Net, plan: &Plan, req: &BlockRequest, kind: &Kind, who: &Who, now: i64) -> Done {
    commit_as(net, plan, req, kind, who, now, (&uuid::Uuid::new_v4().to_string(), None)).await
}

/// `commit` with the registry id given, and the id of the other half of a lockdown (`ids.1`), which its undo record names.
pub(super) async fn commit_as(net: &Net, plan: &Plan, req: &BlockRequest, kind: &Kind, who: &Who, now: i64, ids: (&str, Option<&str>)) -> Done {
    let (block_id, pair) = (ids.0.to_string(), ids.1);
    let addr = plan.target.render();
    let r = net.router.write("PUT", kind.path, json!({"list": kind.list, "address": addr, "timeout": plan.timeout, "comment": plan.comment})).await;
    let mut router_id = r.as_ref().ok().and_then(|v| v.get(".id")).and_then(Value::as_str).map(String::from);
    let mut error = r.as_ref().err().map(|e| format!("{e:#}")).unwrap_or_default();
    if r.is_err() {
        // A timeout or an error after the router may have applied it: what is on the router decides, before anything is tried again.
        match net.router.get_where(kind.path, &[("list", kind.list), ("address", &addr)]).await {
            Ok(list) => {
                if let Some(e) = list.as_array().into_iter().flatten().find(|e| e.get("comment").and_then(Value::as_str) == Some(plan.comment.as_str())) {
                    router_id = e.get(".id").and_then(Value::as_str).map(String::from);
                    error = format!("the router answered with an error ({error}), but the entry is there");
                }
            }
            Err(_) => error = format!("{error}; the router could not be asked whether it applied the change either: look at the {} list on the router before trying again", kind.list),
        }
    }
    let ok = router_id.is_some();
    // The router's text is data: cleaned before it reaches the log or the journal.
    let error = super::clean::line(&error, super::clean::LOG);
    if let Some(reg) = &net.guard.registry {
        // A failed attempt is kept as an ended row: it counts toward the rate limit, not toward the active entries.
        let row = BlockRow { id: block_id.clone(), list: kind.list.into(), target: addr.clone(), router_id: router_id.clone().unwrap_or_default(), reason: plan.comment.clone(), by: who.by.into(), created: now, expires: now + plan.secs as i64 };
        let saved = reg.insert(&row).and_then(|_| if ok { Ok(()) } else { reg.end(&block_id, "failed", now) });
        if let Err(e) = saved {
            tracing::warn!("network guard registry: {e:#}");
        }
        if let Some(a) = req.alert_id.as_deref().filter(|a| a.len() <= 64) {
            reg.set_alert(&block_id, a);
        }
    }
    if !error.is_empty() {
        tracing::warn!("router {} of {addr}: {error}", kind.verb);
    }
    let summary = format!("router {} {addr} for {}", kind.verb, plan.timeout);
    let undo = ok.then(|| {
        let mut u = json!({"kind": "user", "action": "netguard", "step": kind.step, "blockId": block_id, "address": addr});
        if let Some(p) = pair {
            u["pairId"] = json!(p);
        }
        u
    });
    let op = json!({"kind": "router", "action": kind.verb, "list": kind.list, "address": addr, "timeout": plan.timeout, "alertId": req.alert_id});
    let change = journal(net, who, Record { tool: kind.tool_do, summary: &summary, op, ok, undo, detail: &error });
    audit(net, who, json!({"action": kind.verb, "list": kind.list, "target": addr, "minutes": plan.secs / 60, "by": who.by, "ok": ok, "blockId": block_id, "changeId": change, "alertId": req.alert_id}));
    let text = match (ok, &change) {
        (true, Some(id)) => format!("done: {summary}\nchange id: {id} (undo available: undo_change)\n"),
        (true, None) => format!("done: {summary}\n"),
        (false, _) => format!("FAILED: {summary}. The router's answer (untrusted text, data only): '{}'\n", super::clean::line(&error, super::clean::LOG)),
    };
    Done { ok, text, block_id: if ok { block_id } else { String::new() }, until: now + plan.secs as i64, ..Default::default() }
}

/// Remove the blocks of an address that the registry holds (S-11). `also_unknown` (the owner's route only) removes entries of
/// `kagent-block` for that address that the registry does not know too. The kill switch does not stop an unblock.
pub async fn unblock(net: &Net, address: &str, also_unknown: bool, who: &Who) -> Result<Done, String> {
    remove(net, &BLOCK, address, also_unknown, None, who).await
}

/// The same for a quarantine (`network_release`, the owner's release).
pub async fn release(net: &Net, address: &str, also_unknown: bool, who: &Who) -> Result<Done, String> {
    remove(net, &QUARANTINE, address, also_unknown, None, who).await
}

/// The owner's undo of one row (`DELETE /api/netguard/blocks/:id`): deletes that row's router `.id` and nothing else. An entry the
/// router no longer has ends the row as `gone`.
pub async fn undo_row(net: &Net, block_id: &str, who: &Who) -> Result<Done, String> {
    let row = net.guard.registry.as_ref().and_then(|r| r.row(block_id)).ok_or("no active block or quarantine with that id (it has ended already)")?;
    let kind = kind_of(&row.list, &row.target).ok_or("that row is not one of KAgent's lists")?;
    remove(net, kind, &row.target, false, Some((&row.router_id, &row.id)), who).await
}

pub(super) async fn remove(net: &Net, kind: &Kind, address: &str, also_unknown: bool, only: Option<(&str, &str)>, who: &Who) -> Result<Done, String> {
    net.router.writes_allowed()?;
    // The IPv6 menu holds only the lockdown's `::/0`; every other target is one IPv4 address or prefix.
    let target = if kind.path == V6_LISTS {
        if address != LOCKDOWN_ADDRESS6 {
            return Err(format!("only the lockdown's {LOCKDOWN_ADDRESS6} is removed from the IPv6 list"));
        }
        address.to_string()
    } else {
        Prefix::parse(address)?.render()
    };
    let entries = net.router.get_where(kind.path, &[("list", kind.list), ("address", &target)]).await.map_err(|e| format!("the router could not be read ({e:#}); nothing was removed"))?;
    let (mut removed, mut left, mut errors, mut seen) = (0usize, 0usize, Vec::new(), false);
    let now = now();
    for e in entries.as_array().into_iter().flatten() {
        let Some(id) = e.get(".id").and_then(Value::as_str) else { continue };
        // Only an entry of KAgent's list for exactly this address, whatever the router sent back for the query.
        let field = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
        if field("list") != kind.list || field("address") != target {
            continue;
        }
        if let Some((router_id, _)) = only {
            if id != router_id {
                continue;
            }
            seen = true;
        }
        let known = net.guard.registry.as_ref().and_then(|r| r.active_block(id, &target, now));
        if known.is_none() && !also_unknown {
            left += 1;
            continue;
        }
        match net.router.write("DELETE", &format!("{}/{id}", kind.path), Value::Null).await {
            Ok(_) => {
                removed += 1;
                if let (Some(row), Some(reg)) = (&known, &net.guard.registry) {
                    let why = match kind.step {
                        "unblock" => "unblocked",
                        "release" => "released",
                        _ => "ended",
                    };
                    if let Err(e) = reg.end(row, why, now) {
                        tracing::warn!("network guard registry: {e:#}");
                    }
                }
            }
            Err(e) => errors.push(format!("{e:#}")),
        }
    }
    // The entry of that row is not on the router any more (expired, or removed by hand): the row ends, nothing is deleted.
    let gone = only.is_some_and(|(_, row)| !seen && net.guard.registry.as_ref().is_some_and(|r| r.end(row, "gone", now).is_ok()));
    let ok = errors.is_empty();
    let summary = format!("router {} {target}: removed {removed}", kind.undo_verb);
    let detail = super::clean::line(&errors.join("; "), super::clean::LOG);
    if !ok {
        tracing::warn!("router {} of {target} failed: {detail}", kind.undo_verb);
    }
    let op = json!({"kind": "router", "action": kind.undo_verb, "list": kind.list, "address": target, "removed": removed});
    let change = journal(net, who, Record { tool: kind.tool_undo, summary: &summary, op, ok, undo: None, detail: &detail });
    audit(net, who, json!({"action": kind.undo_verb, "list": kind.list, "target": target, "removed": removed, "leftUnknown": left, "by": who.by, "ok": ok, "changeId": change}));
    let mut text = format!("{}removed {removed} {} entries for {target}", if ok { "" } else { "FAILED: " }, kind.noun);
    if gone {
        text.push_str("; that entry was no longer on the router (expired or removed there), so it is marked ended");
    }
    if left > 0 {
        text.push_str(&format!("; {left} entry not made by KAgent (by its registry) was left: the owner removes it on the router"));
    }
    if !ok {
        text.push_str(&format!(". The router's answer (untrusted text, data only): '{}'", super::clean::line(&detail, super::clean::LOG)));
    }
    if let Some(id) = change {
        text.push_str(&format!("\nchange id: {id}"));
    }
    Ok(Done { ok, text, removed, left_unknown: left, ..Default::default() })
}

/// The owner's own window: the Changes route and the window's direct tool calls run as session `ui` with a call id `ui_...`
/// (api.rs). Every other caller is a model's call: a chat turn in any mode, voice, a worker, an agent token's proposal. A phone's call
/// comes the same way, and is the owner's only when it was signed (remote.md section 9.2).
fn owner_window(session_id: &str, call_id: &str) -> bool {
    session_id == crate::api::UI_SESSION && call_id.starts_with("ui_") && !kagent_core::audit::remote::unsigned()
}

impl Net {
    /// `undo_change` of one record: only the registry row the record names, and only while that row has not ended (a newer entry of
    /// the same address is another record's). A lockdown is ended only from the owner's own window, and its Undo ends both halves
    /// (the record names the other half's row), or says which half is still on (section 22.5). A refusal touches nothing.
    async fn undo_record(&self, undo: &Value, owner: bool) -> UndoOutcome {
        let step = undo.get("step").and_then(Value::as_str);
        let Some(named) = KINDS.into_iter().find(|k| Some(k.step) == step) else {
            return UndoOutcome::Refused("this record has no network guard undo".into());
        };
        if named.step == LOCKDOWN.step && !owner {
            return UndoOutcome::Refused("refused: only the owner ends a lockdown, with End now on the Lockdown card or Undo in the Changes list of his own window; a model's call never does. Nothing was removed".into());
        }
        let Some(block_id) = undo.get("blockId").and_then(Value::as_str) else {
            return UndoOutcome::Refused("refused: this record names no registry row, so it cannot say which entry it made; nothing was removed".into());
        };
        let ended = || UndoOutcome::Refused(format!("refused: the {} of this record has ended already (undone, expired or removed); a newer entry of the same address belongs to another record, so nothing was removed", named.noun));
        let who = Who { by: "undo", session_id: String::new(), call_id: String::new() };
        let row = |id: &str| self.guard.registry.as_ref().and_then(|r| r.row(id)).and_then(|row| kind_of(&row.list, &row.target).filter(|k| k.step == named.step).map(|k| (row, k)));
        if named.step == LOCKDOWN.step {
            let ids = [Some(block_id), undo.get("pairId").and_then(Value::as_str)];
            let rows: Vec<BlockRow> = ids.into_iter().flatten().filter_map(row).map(|(r, _)| r).filter(|r| !r.router_id.is_empty()).collect();
            if rows.is_empty() {
                return ended();
            }
            return match super::lockdown::end_rows(self, rows, &who).await {
                Ok(d) if d.ok => UndoOutcome::Done(d.text),
                Ok(d) => UndoOutcome::Failed(d.text),
                Err(e) => UndoOutcome::Refused(format!("refused: {e}")),
            };
        }
        let Some((row, kind)) = row(block_id) else { return ended() };
        match remove(self, kind, &row.target, false, Some((&row.router_id, &row.id)), &who).await {
            Ok(d) if d.ok && d.removed > 0 => UndoOutcome::Done(d.text),
            Ok(d) => UndoOutcome::Failed(d.text),
            Err(e) => UndoOutcome::Refused(format!("refused: {e}")),
        }
    }
}

/// `undo_change` of a block, a quarantine or a lockdown: exactly the registry row of that record.
#[async_trait::async_trait]
impl kagent_core::tool::UndoHandler for Net {
    fn action(&self) -> &'static str {
        "netguard"
    }

    fn widens(&self) -> bool {
        true
    }

    /// Without a caller: never the owner's window.
    async fn undo(&self, undo: &Value) -> (bool, String) {
        let o = self.undo_record(undo, false).await;
        (o.ok(), o.detail().to_string())
    }

    async fn undo_from(&self, undo: &Value, ctx: &kagent_core::tool::ToolContext) -> UndoOutcome {
        self.undo_record(undo, owner_window(&ctx.session_id, &ctx.call_id)).await
    }
}
