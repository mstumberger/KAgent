//! `health` (docs/specs/health.md): scan, explain, and fix one cause at a time.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::parse;
use crate::health;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};

pub struct Health {
    contract: ToolContract,
}

impl Health {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "health",
                "Health check and cleanup of this machine. scan: find what crashes and fills the disk and memory (crashes, failed units, core dumps, caches, leaked temp folders, a container build cache, programs a saved session restores only to crash) and group it by cause. explain: one cause in full (id from the scan). fix: ONE cause at a time, only the part that needs no root, after the owner approves; it backs up what it edits and can be undone from Changes. The commands that need root are shown to the owner as text; KAgent never runs them.",
                json!({"type":"object","required":["action"],"properties":{
                    "action":{"type":"string","enum":["scan","explain","fix"],"description":"scan: find and group; explain: one cause (id) or the last scan; fix: the no-root part of one cause (id)"},
                    "id":{"type":"string","description":"the cause id from the scan (crash:<program>, ram:leftovers, ...); fix needs it, never 'all'"},
                    "files":{"type":"array","items":{"type":"string"},"description":"fix only: exact paths of crash reports or dumps newer than 7 days the owner named; nothing newer is touched otherwise"}
                }}),
            )
            .mutating(SideEffect::System, Risk::High)
            .destructive()
            .timeout(120_000, 300_000),
        }
    }
}

impl Default for Health {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HealthArgs {
    pub action: Option<String>,
    pub id: Option<String>,
    pub files: Option<Vec<String>>,
    /// Read by the agent (`calls.rs`), not by the tool.
    #[serde(rename = "timeout_ms")]
    pub timeout_ms: Option<u64>,
}

/// The files the owner named: full paths only, no `..`.
fn named_files(files: &[String]) -> Result<Vec<std::path::PathBuf>, String> {
    files
        .iter()
        .map(|f| {
            let p = std::path::PathBuf::from(f);
            if p.is_absolute() && !p.components().any(|c| matches!(c, std::path::Component::ParentDir)) { Ok(p) } else { Err(format!("'{f}' is not a full path")) }
        })
        .collect()
}

/// Ids the model might send meaning "everything": there is no fix-all.
pub fn is_all(id: &str) -> bool {
    matches!(id.trim().to_ascii_lowercase().as_str(), "" | "all" | "*" | "everything")
}

#[async_trait]
impl Tool for Health {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let action = input.get("action").and_then(Value::as_str).unwrap_or("scan");
        let id = input.get("id").and_then(Value::as_str).unwrap_or("?");
        if action == "fix" {
            let mut a = CallAssessment::from_contract(&self.contract, format!("health fix {id} (the part that needs no root)"), format!("health fix {id}"));
            // Always asks: in every mode, from voice, Telegram and an outside agent; no stored rule covers it.
            a.always_ask = true;
            return a.destructive();
        }
        CallAssessment::from_contract(&self.contract, format!("health {action}"), format!("health {action}")).as_read_only()
    }

    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let args: HealthArgs = serde_json::from_value(input.clone()).ok()?;
        if args.action.as_deref() != Some("fix") {
            return None;
        }
        let id = args.id.filter(|i| !is_all(i))?;
        let named = named_files(args.files.as_deref().unwrap_or(&[])).ok()?;
        let env = health::real_env(ctx);
        Some(health::fix_exec::preview_fix(&health::collect::ExecRunner::new(ctx), &env, &id, &named).await)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: HealthArgs = parse(input)?;
        match args.action.as_deref() {
            Some("scan") | None => {
                let report = health::scan(&ctx).await;
                Ok(ToolOutput::ok(health::render::render_report(&report)))
            }
            Some("explain") => {
                let report = match health::last_report() {
                    Some(r) => r,
                    None => health::scan(&ctx).await,
                };
                match args.id.as_deref().filter(|i| !i.is_empty()) {
                    None => Ok(ToolOutput::ok(health::render::render_report(&report))),
                    Some(id) => match report.causes.iter().find(|c| c.id == id) {
                        Some(c) => Ok(ToolOutput::ok(health::render::render_cause(c))),
                        None => Ok(ToolOutput::not_done(&format!("no cause '{id}' in the last scan"), "run health scan and use an id from it")),
                    },
                }
            }
            Some("fix") => match args.id.as_deref() {
                Some(id) if !is_all(id) => {
                    let named = match named_files(args.files.as_deref().unwrap_or(&[])) {
                        Ok(n) => n,
                        Err(e) => return Ok(ToolOutput::not_done(&e, "name files by their full path")),
                    };
                    let env = health::real_env(&ctx);
                    Ok(health::fix_exec::fix_with(&health::collect::ExecRunner::new(&ctx), &env, &ctx, id, &named).await)
                }
                _ => Ok(ToolOutput::not_done("fix needs the id of one cause; there is no fix-all", "run health scan, then ask to fix one cause by its id")),
            },
            Some(other) => Ok(ToolOutput::error(format!("unknown action '{other}': use scan, explain or fix"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_explain_are_read_only_and_fix_always_asks() {
        let t = Health::new();
        for a in ["scan", "explain"] {
            let x = t.assess(&json!({"action": a}));
            assert!(x.read_only && !x.needs_approval && !x.always_ask && !x.destructive, "{a}");
        }
        let f = t.assess(&json!({"action": "fix", "id": "crash:x"}));
        assert!(!f.read_only && f.needs_approval && f.always_ask && f.destructive && !f.privileged);
        assert!(f.summary.contains("crash:x") && f.summary.contains("no root"));
    }

    #[test]
    fn the_group_is_system_and_there_is_no_fix_all() {
        assert_eq!(super::super::group_of("health"), "system");
        for id in ["", "all", "ALL", "*", " everything "] {
            assert!(is_all(id), "{id:?}");
        }
        assert!(!is_all("crash:x"));
    }

    #[tokio::test]
    async fn fix_without_an_id_or_with_all_is_not_done() {
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 24_000);
        for input in [json!({"action": "fix"}), json!({"action": "fix", "id": "all"})] {
            let o = Health::new().call(input, ctx.clone()).await.unwrap();
            assert_eq!(o.kind, crate::tool::ResultKind::NotDone);
            assert!(o.content.contains("no fix-all"), "{}", o.content);
        }
    }
}
