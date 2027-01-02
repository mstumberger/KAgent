//! Diagrams in an answer (docs/specs/diagrams.md): the `diagram_show` tool checks the typed data (`kagent_core::diagram`), keeps the
//! checked form under `<data>/diagrams/<session>/<n>.json` and answers the marker line; `GET /api/diagrams/:session/:id` serves it back.
//! The data is model output: it is stored and served here and drawn by the page as text, never run.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::{Path as WebPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use kagent_core::diagram::{self, Diagram};
use kagent_core::session::SessionStore;
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use serde_json::{json, Value};

mod edit;
pub use edit::post_edit;

use crate::panels::{plain_id, Panel, Panels};
use crate::server::ApiResult;
use crate::AppState;

/// The session of an MCP caller has no chat window (tools.md section 22).
pub const NO_SESSION: &str = "diagrams need a chat session";

/// The line the tool answers and the page draws (diagrams.md section 3).
pub fn marker(session: &str, n: usize) -> String {
    format!("::diagram{{id=\"{session}/{n}\"}}")
}

/// The diagrams of every session, under `<data>/diagrams`: the panel store it shares with the widgets (`panels.rs`).
#[derive(Clone, Debug)]
pub struct Diagrams {
    panels: Panels,
}

impl Diagrams {
    pub fn new(data: impl Into<PathBuf>) -> Self {
        Self { panels: Panels::new(data, "diagrams", "json") }
    }

    /// Saves a checked diagram of the session under its next number and answers that number.
    pub async fn save(&self, session: &str, diagram: &Diagram) -> anyhow::Result<usize> {
        if !plain_id(session) {
            anyhow::bail!(NO_SESSION);
        }
        self.panels.save(session, &[], &serde_json::to_vec(diagram)?).await
    }

    /// The stored form of diagram `n` of a session, as the route serves it.
    async fn bytes(&self, session: &str, n: usize) -> ApiResult<Vec<u8>> {
        Ok(self.panels.read(session, &n.to_string(), "diagram").await?.bytes)
    }

    /// The diagrams of a session go with it (diagrams.md section 4).
    pub async fn remove_all(&self, sessions: &[String]) {
        self.panels.remove_all(sessions).await;
    }

    /// A session and the subagents hanging off it (their diagrams go together).
    pub async fn family(&self, sessions: &SessionStore, id: &str) -> Vec<String> {
        self.panels.family(sessions, id).await
    }

    /// The answer of `GET /api/diagrams/:session/:id`: the checked form as `application/json`. 400 for a session id that is not
    /// plain or a number out of range, 404 when there is no such diagram.
    pub async fn stored(&self, session: &str, id: &str) -> ApiResult<Response> {
        let Panel { bytes, .. } = self.panels.read(session, id, "diagram").await?;
        Ok((StatusCode::OK, [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], bytes).into_response())
    }
}

/// `GET /api/diagrams/{session}/{id}`: behind the bearer token like every `/api` route.
pub async fn get_diagram(State(st): State<Arc<AppState>>, WebPath((session, id)): WebPath<(String, String)>) -> Response {
    match st.diagrams.stored(&session, &id).await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

const DESCRIPTION: &str = "Draw a diagram inside your answer, for order, connection or time: `sequence` (who calls whom, in order), `waterfall` (spans on one time axis) or `flow` (boxes and arrows: parts, a process, states). For a number or a table use widget_show instead. You write typed data, KAgent checks and draws it. It returns one marker line: put it alone on its own line where the diagram belongs, and do not repeat the data in the text. evidence: measured = read on this machine in this conversation; from_source = read from code or a document; illustrative = an explanation, not a record. Drawn from real code or a workflow: name it in source. Every problem is named at once: repair all, call again.";

/// The input schema. The lists and the enums sit under `anyOf`: the shared schema check does not look into it, so one refusal of
/// this tool names every problem, and a list may come as a JSON text (the S20 trap).
fn schema() -> Value {
    let word = |words: &[&str]| json!({"type":"string","enum":words});
    let text = json!({"type":"string"});
    let number = json!({"type":"number"});
    let list = |required: &[&str], properties: Value, said: &str| {
        json!({"anyOf":[{"type":"array","items":{"type":"object","required":required,"properties":properties}},{"type":"string"}],"description":said})
    };
    json!({"type":"object","required":["title","type","evidence"],"properties":{
        "title":{"type":"string","description":"one line, 1-80 characters"},
        "type":{"anyOf":[word(&diagram::TYPES)]},
        "evidence":{"anyOf":[word(&diagram::EVIDENCE)]},
        "source":{"anyOf":[{"type":"array","items":{"type":"object","properties":{"file":text,"symbol":text,"workflow":text}}},{"type":"string"}],"description":"drawn from: {file, symbol?} (relative to project) or {workflow}; at most 12"},
        "actors":list(&["id","label"], json!({"id":text,"label":text,"sub":text}), "sequence: 2-12; id 1-40 of A-Za-z0-9._-, label 1-60, sub 1-40"),
        "messages":list(&["from","to","label"], json!({"from":text,"to":text,"label":text,"kind":word(&["call","return","async","fail"])}), "sequence: 1-40 in order; from/to are actor ids, may be equal; label 1-60"),
        "unit":{"anyOf":[word(&["us","ms","s"])],"description":"waterfall"},
        "spans":list(&["id","name","start"], json!({"id":text,"name":text,"start":number,"end":number,"parent":text,"status":word(&["ok","error","cancelled","running"])}), "waterfall: 1-200; name 1-60; start, end from 0 in unit; only running may lack end; parent is a span id"),
        "nodes":list(&["id","label"], json!({"id":text,"label":text,"sub":text,"kind":word(&["step","start","decision","service","store","external","wait","ok","fail"]),"group":text}), "flow: 1-40; label 1-60, sub 1-40; group 1-40 frames its nodes, at most 8"),
        "edges":list(&["from","to"], json!({"from":text,"to":text,"label":text,"kind":word(&["normal","async","back","fail"])}), "flow: 0-60; from/to are node ids; label 1-60; back returns to an earlier step; one self-loop per node")
    }})
}

/// `diagram_show` (tools.md section 22): MUT, risk low, no approval.
pub struct DiagramShow {
    contract: ToolContract,
    store: Arc<Diagrams>,
}

impl DiagramShow {
    pub fn new(store: Arc<Diagrams>) -> Self {
        let mut contract = ToolContract::read_only("diagram_show", DESCRIPTION, schema()).mutating(SideEffect::Workspace, Risk::Low);
        contract.needs_approval = false; // only what the user's own chat shows
        Self { contract, store }
    }
}

/// The title as the card of the call names it: one line, no control characters, at most 80 characters.
fn summary_title(input: &Value) -> String {
    let title = input.get("title").and_then(Value::as_str).unwrap_or("");
    let line: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().filter(|c| !c.is_control()).take(diagram::MAX_TITLE_CHARS).collect()
}

#[async_trait]
impl Tool for DiagramShow {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        CallAssessment::from_contract(&self.contract, format!("diagram {}", summary_title(input)), "diagram_show".into())
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        if ctx.session_id == "mcp" || !plain_id(&ctx.session_id) {
            return Ok(ToolOutput::error(NO_SESSION));
        }
        let checked = match diagram::check(&input) {
            Ok(d) => d,
            Err(refusal) => return Ok(ToolOutput::error(refusal)),
        };
        let n = match self.store.save(&ctx.session_id, &checked).await {
            Ok(n) => n,
            Err(e) => return Ok(ToolOutput::error(format!("the diagram could not be saved: {e:#}"))),
        };
        Ok(ToolOutput::ok(format!(
            "{}\nPut this line on its own line in your answer, exactly as it is, where the diagram belongs.",
            marker(&ctx.session_id, n)
        )))
    }
}

#[cfg(test)]
#[path = "diagrams/tests.rs"]
mod tests;
