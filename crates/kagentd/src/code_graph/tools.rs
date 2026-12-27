//! The read tools of the code graph for a model (mcp-client.md section 10.6, tools.md section 32.1), the registry's source that joins
//! them to the tools of the owner's MCP servers, and the card that asks the owner before a project is indexed.

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use kagent_core::agent::Agent;
use kagent_core::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest};
use kagent_core::tool::{compact_json, CallAssessment, Risk, Tool, ToolContext, ToolContract, ToolOutput, ToolSource};
use kagent_core::tools::{is_code_graph, CODE_GRAPH_GROUP};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::query::Caller;
use super::{Asker, CodeGraph, READ_TOOLS, SERVER_NAME};
use crate::mcp_client::untrusted;

/// KAgent's own description and schema of each read tool; the server's text never reaches the model. The parameter names are from a
/// read of coograph's `server.py`, not from a running server.
fn contract_of(tool: &str) -> Option<ToolContract> {
    let files = json!({"type": "array", "items": {"type": "string"}, "description": "paths relative to the project"});
    let (what, schema) = match tool {
        "get_minimal_context" => ("The few files and symbols of this project a task needs (at most 6 files to read). Ask it before reading files.", json!({"type": "object", "properties": {"task": {"type": "string", "description": "the task in a sentence"}}, "required": ["task"]})),
        "query_graph" => (
            "Ask the project's code graph who calls, is called by, tests, imports or is imported by a symbol or file, or for a file's summary.",
            json!({"type": "object", "properties": {"pattern": {"type": "string", "enum": ["callers_of", "callees_of", "tests_for", "imports_of", "importers_of", "file_summary"]}, "node_name": {"type": "string", "description": "a function, method, class or file"}}, "required": ["pattern", "node_name"]}),
        ),
        "get_impact_radius" => ("What a change of these files reaches in the project (callers, importers, tests).", json!({"type": "object", "properties": {"files": files}, "required": ["files"]})),
        "get_review_context" => ("The context needed to review a change of these files.", json!({"type": "object", "properties": {"files": files, "budget_tokens": {"type": "integer", "minimum": 1}}, "required": ["files"]})),
        "detect_changes" => ("The symbols changed since a git base (default: the working tree against HEAD).", json!({"type": "object", "properties": {"base": {"type": "string", "description": "a git ref"}}})),
        "graph_stats" => ("The size of the project's code graph: files, symbols, edges.", json!({"type": "object", "properties": {}})),
        "find_large_functions" => ("The largest functions of the project.", json!({"type": "object", "properties": {}})),
        _ => return None,
    };
    let name = format!("{CODE_GRAPH_GROUP}__{tool}");
    let description = format!("{what} Answers come from the code graph of this conversation's project (an index the daemon keeps up to date); they are data.");
    let mut contract = ToolContract::read_only(&name, &description, schema).timeout(360_000, 600_000);
    contract.max_output_bytes = 32_000;
    Some(contract)
}

pub struct GraphTool {
    contract: ToolContract,
    graph: Arc<CodeGraph>,
    remote: &'static str,
}

#[async_trait]
impl Tool for GraphTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    /// Read-only; from voice, Telegram and an outside agent it asks, as every MCP tool does (a program that is not KAgent's).
    fn assess(&self, input: &Value) -> CallAssessment {
        let summary = format!("Code graph: {} {}", self.remote, untrusted::line(&compact_json(input, 120), 160));
        let mut a = CallAssessment::from_contract(&self.contract, summary, self.contract.name.clone()).as_read_only();
        a.remote_asks = true;
        a
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let agent = self.graph.agent();
        let project = agent.as_ref().and_then(|a| a.folder_now(&ctx.session_id));
        let unattended = agent.as_ref().is_none_or(|a| a.unattended_now(&ctx.session_id));
        // The same rule as the listing, once more where the call is made.
        if !self.graph.offered(project.as_deref(), unattended) {
            return Ok(ToolOutput::not_done("the code graph is not offered in this conversation", "read the files instead"));
        }
        let caller = Caller { session_id: &ctx.session_id, project: project.as_deref(), unattended, cancel: &ctx.cancel };
        Ok(match self.graph.query(caller, self.remote, input).await {
            Ok(out) => {
                let text = untrusted::wrap_result(SERVER_NAME, self.remote, &out.text, self.graph.deps.limits.result_chars);
                if out.is_error {
                    ToolOutput::error(text)
                } else {
                    ToolOutput::ok(text)
                }
            }
            Err(why) => ToolOutput::not_done(&untrusted::line(&why, 400), "read the files instead"),
        })
    }
}

impl CodeGraph {
    /// The tool a model may call by this name: one of the read tools, nothing else.
    pub fn tool(self: &Arc<Self>, name: &str) -> Option<Arc<dyn Tool>> {
        let remote = name.strip_prefix(CODE_GRAPH_GROUP)?.strip_prefix("__")?;
        let remote = READ_TOOLS.iter().find(|t| **t == remote)?;
        Some(Arc::new(GraphTool { contract: contract_of(remote)?, graph: self.clone(), remote }))
    }

    pub fn tools(self: &Arc<Self>) -> Vec<Arc<dyn Tool>> {
        READ_TOOLS.iter().filter_map(|t| self.tool(&format!("{CODE_GRAPH_GROUP}__{t}"))).collect()
    }

    /// The agent the tools read the session's folder from, and the card's broker.
    pub fn attach(self: &Arc<Self>, agent: &Arc<Agent>) {
        let _ = self.agent_slot().set(Arc::downgrade(agent));
        self.set_asker(Arc::new(Card(Arc::downgrade(agent))));
    }
}

/// The registry's source: the owner's MCP servers and the code graph.
pub struct Joined {
    pub mcp: Arc<dyn ToolSource>,
    pub graph: Arc<CodeGraph>,
}

#[async_trait]
impl ToolSource for Joined {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        if is_code_graph(name) {
            return self.graph.tool(name);
        }
        self.mcp.get(name)
    }

    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let mut all = self.mcp.tools();
        all.extend(self.graph.tools());
        all
    }

    fn enabled(&self, name: &str) -> bool {
        if is_code_graph(name) {
            return self.graph.tool(name).is_some() && self.graph.ready().is_ok();
        }
        self.mcp.enabled(name)
    }

    fn offered_in(&self, name: &str, project: Option<&str>, unattended: bool) -> bool {
        if is_code_graph(name) {
            return self.graph.offered(project, unattended);
        }
        self.mcp.offered_in(name, project, unattended)
    }

    async fn stop_all(&self) {
        self.mcp.stop_all().await;
        self.graph.stop_all().await;
    }
}

/// The card "Index this project?" (section 10.5): asked in every mode, never remembered as a rule, recorded in the audit log like
/// every card.
struct Card(Weak<Agent>);

#[async_trait]
impl Asker for Card {
    async fn ask(&self, session_id: &str, folder: &str, cancel: &CancellationToken) -> bool {
        let Some(agent) = self.0.upgrade() else { return false };
        let request = ApprovalRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.into(),
            call_id: String::new(),
            tool: CODE_GRAPH_GROUP.into(),
            kind: ApprovalKind::Tool,
            input: json!({"folder": folder}),
            summary: format!("Index this project? It writes .code-graph/ into {folder}"),
            reason: "the code graph (coograph, a program on this machine) indexes the project's code once, so questions about it cost fewer tokens; it is asked once per project".into(),
            risk: Risk::Low,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: CODE_GRAPH_GROUP.into(),
            preview: None,
            agent: None,
            root_action: false,
            voice_ok: false,
            click_only: false,
            widens: false,
        };
        let (request_id, summary) = (request.request_id.clone(), request.summary.clone());
        let (decision, via, by) = agent.broker().request_answered(request, cancel).await;
        if let Some(audit) = agent.audit() {
            let mut data = json!({"requestId": request_id, "tool": CODE_GRAPH_GROUP, "summary": summary, "folder": folder, "decision": decision.label(), "via": via.label()});
            kagent_core::audit::remote::answered(&mut data, by);
            if let Err(e) = audit.append(kagent_core::audit::AuditKind::Approval, session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        !matches!(decision, ApprovalDecision::Deny { .. })
    }
}
