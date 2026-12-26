//! The `journal` tool and its argv builder (moved from services.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::exec::exec;
use super::super::parse;
use super::{render, valid_unit};
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};

pub struct Journal {
    contract: ToolContract,
}

#[derive(Deserialize, Default)]
pub struct JournalArgs {
    pub unit: Option<String>,
    pub priority: Option<String>,
    pub since: Option<String>,
    pub grep: Option<String>,
    pub lines: Option<usize>,
    pub kernel: Option<bool>,
    pub boot: Option<i64>,
    pub scope: Option<String>,
}

/// Pure argv builder (tools.md section 3, journal). Returns an error string when a
/// value would let the model smuggle extra argv into journalctl.
pub fn journal_argv(a: &JournalArgs) -> Result<Vec<String>, String> {
    let mut argv = vec![
        "journalctl".to_string(),
        "--no-pager".into(),
        "-o".into(),
        "short-iso".into(),
        "-n".into(),
        a.lines.unwrap_or(100).clamp(1, 500).to_string(),
    ];
    if a.scope.as_deref() == Some("user") {
        argv.push("--user".into());
    }
    if let Some(u) = &a.unit {
        if !valid_unit(u) {
            return Err(format!("invalid unit name '{u}'"));
        }
        argv.push("-u".into());
        argv.push(u.clone());
    }
    if let Some(p) = &a.priority {
        const P: [&str; 8] = ["emerg", "alert", "crit", "err", "warning", "notice", "info", "debug"];
        if !P.contains(&p.as_str()) {
            return Err(format!("invalid priority '{p}'"));
        }
        argv.push("-p".into());
        argv.push(p.clone());
    }
    if let Some(s) = &a.since {
        if s.chars().any(|c| ";|&$`".contains(c)) {
            return Err("since may not contain ; | & $ or backticks".into());
        }
        argv.push("--since".into());
        argv.push(s.clone());
    }
    if let Some(g) = &a.grep {
        if g.is_empty() {
            return Err("grep must not be empty".into());
        }
        argv.push("-g".into());
        argv.push(g.clone());
    }
    if a.kernel == Some(true) {
        argv.push("-k".into());
    }
    if let Some(b) = a.boot {
        argv.push("-b".into());
        argv.push(b.to_string());
    }
    Ok(argv)
}

impl Journal {
    pub fn new() -> Self {
        Self {
            contract: ToolContract::read_only(
                "journal",
                "Read the systemd journal: filter by unit, priority, time, regex, kernel messages, boot number.",
                json!({"type":"object","properties":{
                    "unit":{"type":"string"},
                    "priority":{"type":"string","enum":["emerg","alert","crit","err","warning","notice","info","debug"],"description":"max priority, e.g. err shows emerg..err"},
                    "since":{"type":"string","description":"e.g. '1 hour ago', 'today', '2026-11-20 10:00'"},
                    "grep":{"type":"string","description":"regex filter on message"},
                    "lines":{"type":"integer","description":"default 100, max 500"},
                    "kernel":{"type":"boolean"},
                    "boot":{"type":"integer","description":"0 = current boot, -1 = previous"},
                    "scope":{"type":"string","enum":["system","user"]}
                }}),
            )
            .timeout(20_000, 60_000),
        }
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for Journal {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: JournalArgs = parse(input)?;
        let argv = match journal_argv(&args) {
            Ok(argv) => argv,
            Err(e) => return Ok(ToolOutput::error(e)),
        };
        let r = exec(&ctx, &argv).run().await;
        Ok(render(r))
    }
}
