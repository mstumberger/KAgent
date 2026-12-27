//! measure, undo_change, list_changes (docs/specs/tools.md section 8). Split from
//! change.rs to keep files small.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::exec::exec;
use super::read_trim;
use super::undo_path::{self, Undone};
use crate::agent::hooks::protect;
use crate::journal::{Change, ChangeStatus};
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolServices, UndoOutcome};

// ---------------------------------------------------------------- measure

pub struct Measure {
    contract: ToolContract,
}

impl Measure {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "measure",
                "Quick metrics for before/after comparisons around a change: boot time, memory, thermal, cpu, network latency. Call it before and after every change and report the difference.",
                json!({"type":"object","properties":{"kind":{"type":"string","enum":["boot","memory","thermal","cpu","network","all"],"description":"default all"}}}),
            ),
        }
    }
}

impl Default for Measure {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn measure(ctx: &ToolContext, kind: &str) -> String {
    let mut out = Vec::new();
    let all = kind == "all";
    if all || kind == "boot" {
        let t = exec(ctx, &["systemd-analyze", "time"]).run().await.map(|r| r.stdout.lines().next().unwrap_or("").to_string()).unwrap_or_default();
        out.push(format!("boot: {}", t.trim()));
    }
    if all || kind == "memory" {
        let mi = read_trim("/proc/meminfo").await.unwrap_or_default();
        let get = |k: &str| mi.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) / 1024;
        out.push(format!("memory MiB: total {} available {} swap used {}", get("MemTotal:"), get("MemAvailable:"), get("SwapTotal:").saturating_sub(get("SwapFree:"))));
    }
    if all || kind == "thermal" {
        let snap = super::sys::system_snapshot().await;
        let max = snap["temperatures"].as_array().map(|a| a.iter().filter_map(|t| t["celsius"].as_f64()).fold(f64::MIN, f64::max)).filter(|m| *m > f64::MIN);
        let gpu = exec(ctx, &["nvidia-smi", "--query-gpu=temperature.gpu", "--format=csv,noheader"]).run().await.ok().filter(|r| r.success()).map(|r| r.stdout.trim().to_string());
        out.push(format!("thermal C: max zone {} gpu {}", max.map(|m| format!("{m:.1}")).unwrap_or("?".into()), gpu.unwrap_or("?".into())));
    }
    if all || kind == "cpu" {
        let load = read_trim("/proc/loadavg").await.unwrap_or_default();
        out.push(format!("load: {}", load.split_whitespace().take(3).collect::<Vec<_>>().join(" ")));
        let ps = exec(ctx, &["ps", "-eo", "pcpu,comm", "--sort=-pcpu", "--no-headers"]).run().await.map(|r| r.stdout.lines().take(5).map(|l| l.trim().to_string()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        out.push(format!("top cpu: {ps}"));
    }
    if all || kind == "network" {
        let p = exec(ctx, &["ping", "-c3", "-W1", "-q", "1.1.1.1"]).run().await.map(|r| r.stdout.lines().last().unwrap_or("").to_string()).unwrap_or_default();
        out.push(format!("ping 1.1.1.1: {}", if p.is_empty() { "unreachable".into() } else { p }));
    }
    out.join("\n")
}

#[async_trait]
impl Tool for Measure {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let kind = input.get("kind").and_then(Value::as_str).unwrap_or("all").to_string();
        Ok(ToolOutput::ok(measure(&ctx, &kind).await))
    }
}

// ---------------------------------------------------------------- undo_change / list_changes

pub struct UndoChange {
    contract: ToolContract,
    /// What `prime_with` read of a change: whether its undo widens (`assess` cannot read the journal).
    looked_up: Mutex<HashMap<String, bool>>,
}

/// The most changes `looked_up` holds.
const LOOKED_UP: usize = 256;

/// Whether an undo is one a phone signs (remote.md section 9.2): it runs as root, takes a guard of the machine away, or writes a file that
/// a file tool may write only with a card or a Step-up (KAgent's own configuration, a skill).
fn widens(undo: &Value, services: &ToolServices) -> bool {
    let text = |key: &str| undo.get(key).and_then(Value::as_str);
    let guard = || text("action").is_some_and(|a| services.undo.read().unwrap().iter().any(|h| h.action() == a && h.widens()));
    let file = || ["path", "to"].into_iter().filter_map(text).any(|p| protect::is_protected(p) || protect::instructions::is_skill(p));
    undo.get("op").is_some() || guard() || file()
}

impl UndoChange {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "undo_change",
                "Undo a change KAgent made earlier, by change id (see list_changes).",
                json!({"type":"object","required":["change_id"],"properties":{"change_id":{"type":"string"}}}),
            )
            .mutating(SideEffect::System, Risk::Medium)
            .timeout(120_000, 600_000),
            looked_up: Mutex::default(),
        }
    }
}

impl Default for UndoChange {
    fn default() -> Self {
        Self::new()
    }
}

/// Run a journaled undo. Root undos go through the helper; user undos restore a backup
/// or run the recorded argv.
pub async fn run_undo(ctx: &ToolContext, change_id: &str) -> anyhow::Result<ToolOutput> {
    run_undo_in(ctx, change_id, &super::xdg::home(), Path::new(crate::health::CRASH_DIR)).await
}

/// `run_undo` with the home folder and the crash folder a file undo is judged against (tools.md section 8, `undo_change`).
pub(crate) async fn run_undo_in(ctx: &ToolContext, change_id: &str, home: &Path, crash_dir: &Path) -> anyhow::Result<ToolOutput> {
    let services = ctx.services()?;
    let mut change = services.journal.get(change_id)?;
    // A change of a conversation the call may not receive is answered as an id that does not exist (routes.md section 12.12.6).
    if !may_see(ctx, &change) {
        return Err(std::io::Error::from_raw_os_error(2).into());
    }
    if change.status != ChangeStatus::Applied {
        return Ok(ToolOutput::error(format!("change {change_id} is {:?}; only applied changes can be undone", change.status)));
    }
    let Some(undo) = change.undo.clone() else {
        return Ok(ToolOutput::error(format!("change {change_id} ({}) has no automatic undo", change.summary)));
    };
    let handler = undo.get("action").and_then(Value::as_str).and_then(|a| services.undo.read().unwrap().iter().find(|h| h.action() == a).cloned());
    let (ok, detail) = if undo.get("op").is_some() {
        let r = services.priv_client.call(ctx, &undo).await?;
        (r.ok, format!("{}{}", r.stdout.trim(), r.message.map(|m| format!("\n{m}")).unwrap_or_default()))
    } else if let Some(handler) = handler {
        match handler.undo_from(&undo, ctx).await {
            // Nothing was touched: the change stays `Applied`, so the owner's own Undo still works.
            UndoOutcome::Refused(why) => return Ok(ToolOutput::error(format!("refused: the undo of {} ({}) was not run, and the change stays as it was\n{why}", change.id, change.summary))),
            o => (o.ok(), o.detail().to_string()),
        }
    } else {
        match undo.get("action").and_then(Value::as_str) {
            // A file put back or removed, or a folder health moved to the trash put back: judged again now, inside the record's folder.
            Some(a @ ("restore_file" | "restore_moved")) => {
                let (home, crash_dir, undo) = (home.to_path_buf(), crash_dir.to_path_buf(), undo.clone());
                let file = a == "restore_file";
                let done = tokio::task::spawn_blocking(move || if file { undo_path::restore_file(&home, &undo) } else { undo_path::restore_moved(&home, &crash_dir, &undo) }).await?;
                match done {
                    Undone::Refused(why) => return Ok(ToolOutput::error(format!("refused: the undo of {} ({}) was not run, and the change stays as it was\n{why}", change.id, change.summary))),
                    Undone::Done(d) => (true, d),
                    Undone::Failed(d) => (false, d),
                }
            }
            Some("command") => {
                let argv: Vec<String> = undo["argv"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                if argv.is_empty() {
                    (false, "empty undo command".into())
                } else {
                    let r = exec(ctx, &argv).run().await?;
                    (r.success(), r.render())
                }
            }
            _ => (false, "unknown undo kind".into()),
        }
    };
    change.status = if ok { ChangeStatus::Undone } else { ChangeStatus::UndoFailed };
    change.undone_at = Some(chrono::Utc::now());
    change.note = Some(detail.clone());
    services.journal.save(&change)?;
    let text = format!("{} undo of {} ({})\n{detail}", if ok { "done:" } else { "FAILED:" }, change.id, change.summary);
    Ok(if ok { ToolOutput::ok(text) } else { ToolOutput::error(text) })
}

#[async_trait]
impl Tool for UndoChange {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let id = input.get("change_id").and_then(Value::as_str).unwrap_or("?").to_string();
        let mut a = CallAssessment::from_contract(&self.contract, format!("undo {id}"), format!("undo {id}"));
        a.summary = format!("undo change {id}");
        // A change nobody looked up is judged as one that does.
        a.widens = self.looked_up.lock().unwrap().get(&id).copied().unwrap_or(true);
        a
    }
    async fn prime_with(&self, input: &Value, ctx: &ToolContext) {
        let (Some(id), Ok(services)) = (input.get("change_id").and_then(Value::as_str), ctx.services()) else { return };
        let Ok(change) = services.journal.get(id) else { return };
        let known = change.undo.is_some_and(|undo| widens(&undo, services));
        let mut all = self.looked_up.lock().unwrap();
        if all.len() >= LOOKED_UP {
            all.clear();
        }
        all.insert(id.to_string(), known);
    }
    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let id = input.get("change_id")?.as_str()?;
        let c = ctx.services().ok()?.journal.get(id).ok()?;
        // A withheld change is unknown to this call (routes.md section 12.12.6): nothing of it on the card either.
        if !may_see(ctx, &c) {
            return None;
        }
        Some(format!("{}\nstatus: {:?}\nundo: {}", c.summary, c.status, c.undo.map(|u| u.to_string()).unwrap_or_else(|| "none".into())))
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let id = input.get("change_id").and_then(Value::as_str).unwrap_or_default().to_string();
        run_undo(&ctx, &id).await
    }
}

pub struct ListChanges {
    contract: ToolContract,
}

impl ListChanges {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "list_changes",
                "Changes KAgent made on this machine, newest first, with ids for undo_change.",
                json!({"type":"object","properties":{"limit":{"type":"integer","description":"default 20"}}}),
            ),
        }
    }
}

impl Default for ListChanges {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for ListChanges {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(20).min(200) as usize;
        let all = ctx.services()?.journal.list(if ctx.content_rules().is_some() { 1000 } else { limit });
        if all.is_empty() {
            return Ok(ToolOutput::ok("no changes recorded yet"));
        }
        // The summaries name what other conversations changed: a change of a conversation the call may not receive is left out.
        let (mut shown, mut withheld) = (Vec::new(), false);
        for c in &all {
            if shown.len() == limit {
                break;
            }
            if may_see(&ctx, c) {
                shown.push(c);
            } else {
                withheld = true;
            }
        }
        let mut rows: Vec<String> = shown
            .iter()
            .map(|c| format!("{} {} {:?}{} {}", c.id, c.ts.format("%Y-%m-%d %H:%M"), c.status, if c.undo.is_some() { "" } else { " (no undo)" }, c.summary))
            .collect();
        if rows.is_empty() {
            rows.push("no changes to show".into());
        }
        if withheld {
            rows.push(WITHHELD.into());
        }
        Ok(ToolOutput::ok(rows.join("\n")))
    }
}

/// The last line of `list_changes` when a project's rule kept a change from the call (routes.md section 12.12.6).
pub const WITHHELD: &str = "Some changes are not listed: a project's rule keeps them from this conversation.";

/// Whether the call may see `change`: made in its own conversation, or in one whose project's content it may receive.
pub(crate) fn may_see(ctx: &ToolContext, change: &Change) -> bool {
    match ctx.content_rules() {
        // A change made outside a conversation (the owner's page) carries no project.
        Some(_) if change.session_id.is_empty() => true,
        Some(rules) => rules.may_receive_session_in(&ctx.session_id, &change.session_id),
        None => true,
    }
}

#[cfg(test)]
#[path = "undo_tests.rs"]
mod tests;
