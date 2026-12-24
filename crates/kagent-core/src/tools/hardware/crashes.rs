//! The `crashes` tool (moved from hardware.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::exec::exec;
use super::super::parse;
use super::ro_contract;
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};

pub struct Crashes {
    contract: ToolContract,
}

impl Crashes {
    pub fn new() -> Self {
        Self {
            contract: ro_contract(
                "crashes",
                "Application crashes of the last days (coredumpctl); pass pid for full crash info.",
                json!({"type":"object","properties":{
                    "since":{"type":"string","description":"coredumpctl --since, default -7d"},
                    "pid":{"type":"integer","description":"show details of one coredump"}
                }}),
            ),
        }
    }
}

impl Default for Crashes {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize, Default)]
struct CrashArgs {
    since: Option<String>,
    pid: Option<i64>,
}

#[async_trait]
impl Tool for Crashes {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: CrashArgs = parse(input)?;
        let since = args.since.filter(|s| !s.is_empty()).unwrap_or_else(|| "-7d".into());
        if since.chars().any(|c| ";|&$`".contains(c)) {
            return Ok(ToolOutput::error("since may not contain ; | & $ or backticks"));
        }
        let argv = if let Some(pid) = args.pid.filter(|p| *p > 0) {
            vec!["coredumpctl".into(), "info".into(), pid.to_string(), "--no-pager".into()]
        } else {
            vec![
                "coredumpctl".into(),
                "list".into(),
                "--json=short".into(),
                format!("--since={since}"),
                "--no-pager".into(),
            ]
        };
        let r = exec(&ctx, &argv).run().await;
        Ok(match r {
            Ok(r) if r.success() => ToolOutput::ok(r.render()),
            Ok(r) => ToolOutput::error(r.render()),
            Err(e) => ToolOutput::error(format!("error: {e:#}")),
        })
    }
}
