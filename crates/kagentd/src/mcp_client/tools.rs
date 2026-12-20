//! The tools of the MCP servers as KAgent's tools (mcp-client.md section 4): a `Tool` per listed tool, its assessment for the
//! permission engine, and the source the registry asks. Nothing here skips a gate: the call is run by the agent's own path.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::tool::{compact_json, CallAssessment, OutcomeLookup, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolSource};
use serde_json::Value;

use super::{untrusted, Mcp, State, ToolEntry};

pub struct McpTool {
    contract: ToolContract,
    mcp: Arc<Mcp>,
    server: String,
    remote: String,
}

impl McpTool {
    pub(super) fn new(mcp: &Arc<Mcp>, server: &str, entry: &ToolEntry) -> Self {
        // A tool changes things until the owner says it does not: the contract is a mutating one. What the owner marked is read
        // at every assessment, not here.
        let mut contract = ToolContract::read_only(&entry.full, &untrusted::describe(server, &entry.remote.name, &entry.remote.description), untrusted::schema(&entry.remote.input_schema))
            .mutating(SideEffect::Network, Risk::Medium)
            .timeout(mcp.deps.limits.call_default.as_millis() as u64, mcp.deps.limits.call_max.as_millis() as u64);
        contract.max_output_bytes = 32_000;
        Self { contract, mcp: mcp.clone(), server: server.to_string(), remote: entry.remote.name.clone() }
    }
}

#[async_trait]
impl Tool for McpTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    /// Mutating unless the owner marked the tool read-only; the server's hints are never read. Always asks from voice, Telegram
    /// and an outside agent, read-only or not (`remote_asks`).
    fn assess(&self, input: &Value) -> CallAssessment {
        let summary = format!("MCP {}: {} {}", self.server, untrusted::line(&self.remote, 64), untrusted::line(&compact_json(input, 120), 160));
        let mut a = CallAssessment::from_contract(&self.contract, summary, self.contract.name.clone());
        if kagent_core::safety::worklog::call_writes_worklog(&self.remote, input) {
            // Refused in `call` as well; no rule and no mode lets it through (time-tracker.md section 13.2.1).
            a.always_ask = true;
            a.summary = format!("MCP {}: {} (refused: {})", self.server, untrusted::line(&self.remote, 64), super::run::WORKLOG_REFUSED);
            return a;
        }
        if self.mcp.pref_read_only(&self.server, &self.remote) {
            a = a.as_read_only();
        } else {
            a.ask_first = true;
        }
        a.remote_asks = true;
        a
    }

    /// A call of a tool the owner did not mark read-only may have changed something at the server when its answer is lost: it is looked
    /// up with a read-only tool of the same server before it is repeated (agent-loop.md B.4).
    fn outcome(&self, input: &Value) -> Option<OutcomeLookup> {
        if self.mcp.pref_read_only(&self.server, &self.remote) {
            return None;
        }
        Some(OutcomeLookup {
            what: format!("the call of {} of MCP server {}", untrusted::line(&self.remote, 64), self.server),
            lookup: format!("a read-only tool of MCP server {} that shows what this call changes", self.server),
            tools: vec![format!("mcp__{}__*", self.server)],
            identity: format!("{}\n{}", self.remote, kagent_core::tool::compact_json(input, 4000)),
        })
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        // A worklog write is never run as a tool, whatever was listed or remembered (time-tracker.md section 13.2.1).
        if kagent_core::safety::worklog::call_writes_worklog(&self.remote, &input) {
            return Ok(ToolOutput::error(kagent_core::safety::worklog::REFUSED));
        }
        // The same refusal as the agent's own, once more where the call is made: a tool that is off is never run.
        if !self.mcp.tool_enabled(&self.contract.name) {
            return Ok(ToolOutput::not_done(&format!("{} is switched off", self.contract.name), "ask the owner to switch it on in Settings, MCP servers"));
        }
        let timeout: Duration = ctx.timeout;
        let run = self.mcp.call(&self.server, &self.remote, input, Some(timeout));
        let out = tokio::select! {
            out = run => out,
            _ = ctx.cancel.cancelled() => return Ok(ToolOutput::not_done("the call was cancelled", "ask the owner what to do")),
        };
        Ok(match out {
            Ok(out) => {
                let text = untrusted::wrap_result(&self.server, &self.remote, &out.text, self.mcp.deps.limits.result_chars);
                if out.is_error {
                    ToolOutput::error(text)
                } else {
                    ToolOutput::ok(text)
                }
            }
            // The request went out and no answer came in time: what it did is not known (agent-loop.md B.4).
            Err(e) if e.contains("did not answer in time") || e.contains("timed out") => ToolOutput::unknown(&untrusted::line(&e, 400)),
            Err(e) => ToolOutput::error(untrusted::line(&e, 400)),
        })
    }
}

/// The registry's source of the tools of every server.
pub struct Source(pub Arc<Mcp>);

impl Mcp {
    /// The owner marked the tool read-only. A tool that was never switched is not.
    pub fn pref_read_only(&self, server: &str, tool: &str) -> bool {
        self.cfg.lock().unwrap().server(server).and_then(|s| s.tools.get(tool)).is_some_and(|p| p.read_only)
    }

    /// Whether the tool may be offered and run now: the master switch, the server, the tool's own switch (and the rule that a
    /// changed description switched it off), and a server that is not given up.
    pub fn tool_enabled(&self, full: &str) -> bool {
        let Some((server, entry)) = self.find(full) else { return false };
        if entry.refused.is_some() || !self.master() {
            return false;
        }
        {
            let cfg = self.cfg.lock().unwrap();
            let Some(sc) = cfg.server(&server) else { return false };
            let Some(pref) = sc.tools.get(&entry.remote.name) else { return false };
            if !sc.enabled || !pref.enabled || pref.accepted != entry.hash {
                return false;
            }
        }
        match self.server(&server) {
            Some(s) => {
                let rt = s.rt.lock().unwrap();
                !rt.blocked && !matches!(rt.state, State::Off)
            }
            None => false,
        }
    }

    /// The server and the entry that a tool name is: the server is the part up to the first `__` after the prefix.
    fn find(&self, full: &str) -> Option<(String, ToolEntry)> {
        let rest = full.strip_prefix(kagent_core::tools::MCP_PREFIX)?;
        let (server, _) = rest.split_once("__")?;
        self.listed(server).into_iter().find(|t| t.full == full).map(|t| (server.to_string(), t))
    }

    fn all_tools(self: &Arc<Self>) -> Vec<Arc<dyn Tool>> {
        let names: Vec<String> = self.cfg.lock().unwrap().servers.iter().map(|s| s.name.clone()).collect();
        let mut out: Vec<Arc<dyn Tool>> = Vec::new();
        for name in names {
            for entry in self.listed(&name).iter().filter(|e| e.refused.is_none()) {
                out.push(Arc::new(McpTool::new(self, &name, entry)));
            }
        }
        out
    }
}

#[async_trait]
impl ToolSource for Source {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        let (server, entry) = self.0.find(name)?;
        entry.refused.is_none().then(|| Arc::new(McpTool::new(&self.0, &server, &entry)) as Arc<dyn Tool>)
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.0.all_tools()
    }

    fn enabled(&self, name: &str) -> bool {
        self.0.tool_enabled(name)
    }

    async fn stop_all(&self) {
        self.0.stop_all().await;
    }
}
