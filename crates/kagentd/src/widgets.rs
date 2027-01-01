//! Inline widgets (docs/specs/widgets.md): a small HTML panel the agent puts inside its
//! answer. The `widget_show` tool saves the fragment under `<data>/widgets/<session>/<n>.html`
//! and answers the marker line the UI turns into a sandboxed iframe; `GET
//! /api/widgets/:session/:id` serves one fragment back. A fragment is model output: it is
//! stored and served here, never parsed and never run with any privilege.

#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::{Path as WebPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use kagent_core::session::SessionStore;
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use serde_json::{json, Value};

#[cfg(test)]
use crate::panels::MAX_PER_SESSION;
use crate::panels::{plain_id, Panel, Panels};
use crate::server::ApiResult;
use crate::AppState;

/// At most this many bytes in a fragment (widgets.md section 5).
pub const MAX_BYTES: usize = 24 * 1024;
/// At most this many characters of the title shown above the panel.
pub const MAX_TITLE_CHARS: usize = 80;
/// The session of an MCP caller has no chat window (tools.md section 22).
pub const NO_SESSION: &str = "widgets need a chat session";

/// The line the tool answers and the UI renders (widgets.md sections 1 and 2).
pub fn marker(session: &str, n: usize) -> String {
    format!("::widget{{id=\"{session}/{n}\"}}")
}

/// The title as it is kept and shown: one line of at most 80 characters.
fn clean_title(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TITLE_CHARS).collect()
}

/// The fragment out of the `html` argument: one text, or its lines. `validate_schema` does
/// not look into `anyOf`, so the form is checked here, as `skill_save.body` and
/// `plan_exit.plan` do (the S20 trap: the local server drops a call whose long text sits
/// in a plain `string` it cannot parse).
fn html_of(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Array(lines)) if !lines.is_empty() && lines.iter().all(|l| l.is_string()) => {
            Some(lines.iter().filter_map(|l| l.as_str()).collect::<Vec<_>>().join("\n"))
        }
        _ => None,
    }
}

/// The fragments of every session, under `<data>/widgets`: the panel store it shares with the diagrams (`panels.rs`).
#[derive(Clone, Debug)]
pub struct Widgets {
    panels: Panels,
}

impl Widgets {
    /// The store under `<data>/widgets`.
    pub fn new(data: impl Into<PathBuf>) -> Self {
        Self { panels: Panels::new(data, "widgets", "html") }
    }

    /// Saves a fragment of the session under its next number, with its title, and answers that number. The id is checked
    /// again here, so nothing reaches the disk unchecked.
    pub async fn save(&self, session: &str, title: &str, html: &str) -> anyhow::Result<usize> {
        if !plain_id(session) {
            anyhow::bail!(NO_SESSION);
        }
        let title = clean_title(title);
        self.panels.save(session, &[("title", title.as_bytes())], html.as_bytes()).await
    }

    /// The fragments of one session.
    #[cfg(test)]
    pub async fn remove_session(&self, session: &str) {
        self.panels.remove_session(session).await;
    }

    /// The fragments of a session go with it (widgets.md section 5).
    pub async fn remove_all(&self, sessions: &[String]) {
        self.panels.remove_all(sessions).await;
    }

    /// A session and the subagents hanging off it (their fragments go together).
    pub async fn family(&self, sessions: &SessionStore, id: &str) -> Vec<String> {
        self.panels.family(sessions, id).await
    }

    /// The answer of `GET /api/widgets/:session/:id` (api.md section 6): the fragment as `text/html`, its title in
    /// `X-KAgent-Title` (percent-encoded). 400 for a session id that is not plain or a number out of range, 404 when there is
    /// no such fragment.
    pub async fn fragment(&self, session: &str, id: &str) -> ApiResult<Response> {
        let Panel { dir, n, bytes } = self.panels.read(session, id, "widget").await?;
        let mut res = (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
            bytes,
        )
            .into_response();
        let title = tokio::fs::read_to_string(dir.join(format!("{n}.title"))).await.unwrap_or_default();
        if !title.is_empty() {
            if let Ok(value) = percent_encode(&title).parse() {
                res.headers_mut().insert("x-kagent-title", value);
            }
        }
        Ok(res)
    }
}

/// Every byte but the unreserved ASCII characters as `%XX`: the title is a valid header
/// value whatever its letters (the UI reads it with `decodeURIComponent`).
fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// `GET /api/widgets/{session}/{id}`: behind the bearer token like every `/api` route.
pub async fn get_widget(State(st): State<Arc<AppState>>, WebPath((session, id)): WebPath<(String, String)>) -> Response {
    match st.widgets.fragment(&session, &id).await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

const DESCRIPTION: &str = "Show a small interactive HTML panel (a gauge, bars, a table, a sparkline) inside your answer, for numbers you already have. It saves the fragment and returns one marker line: put that line alone, on its own line, where the panel belongs, and do not repeat the panel's data in the text. Rules: static HTML with its CSS and JS inline; colours only through the theme variables --k-night, --k-glass, --k-ink, --k-dim, --k-ice, --k-ok, --k-bad, --k-signal; no external resources (no web font, script, image or link); one idea per widget; call it once per answer, with the final data (read the data first, build the panel after). Readable at 300 px wide, under 120 lines, nothing that loops forever.";

/// `widget_show` (tools.md section 22): MUT, risk low, no approval.
pub struct WidgetShow {
    contract: ToolContract,
    store: Arc<Widgets>,
}

impl WidgetShow {
    pub fn new(store: Arc<Widgets>) -> Self {
        let mut contract = ToolContract::read_only(
            "widget_show",
            DESCRIPTION,
            json!({"type":"object","required":["title","html"],"properties":{
                "title":{"type":"string","description":"a few words naming the panel; shown above it; at most 80 characters"},
                "html":{"description":"the panel's content: HTML for the body only (no html, head or body tags) with its inline CSS and JS; under 24 KB. One text, or one line per item","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]}
            }}),
        )
        .mutating(SideEffect::Workspace, Risk::Low);
        contract.needs_approval = false; // only what the user's own chat shows
        Self { contract, store }
    }
}

#[async_trait]
impl Tool for WidgetShow {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let title = input.get("title").and_then(Value::as_str).unwrap_or("");
        CallAssessment::from_contract(&self.contract, format!("widget {}", clean_title(title)), "widget_show".into())
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let title = match input.get("title").and_then(Value::as_str) {
            Some(t) => t.to_string(),
            None => return Ok(ToolOutput::error("title is required: a few words naming the panel")),
        };
        let Some(html) = html_of(input.get("html")) else {
            return Ok(ToolOutput::error("html is required: the panel as an HTML fragment, one text or one line per item"));
        };
        if ctx.session_id == "mcp" || !plain_id(&ctx.session_id) {
            return Ok(ToolOutput::error(NO_SESSION));
        }
        if html.trim().is_empty() {
            return Ok(ToolOutput::error("the fragment is empty: write the panel as HTML and call widget_show again"));
        }
        if html.len() > MAX_BYTES {
            return Ok(ToolOutput::error(format!("the widget has {} bytes; at most {MAX_BYTES} are kept: shorten it", html.len())));
        }
        let n = match self.store.save(&ctx.session_id, &title, &html).await {
            Ok(n) => n,
            Err(e) => return Ok(ToolOutput::error(format!("the widget could not be saved: {e:#}"))),
        };
        Ok(ToolOutput::ok(format!(
            "{}\nPut this line on its own line in your answer, exactly as it is, where the panel belongs.",
            marker(&ctx.session_id, n)
        )))
    }
}

#[cfg(test)]
#[path = "widgets/tests.rs"]
mod tests;
