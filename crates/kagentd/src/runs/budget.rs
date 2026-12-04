//! The owner's routes for a task that waits at a budget (workflows.md section 17.6): raise it, or continue with another model. Owner routes only:
//! no `/api/agent/*` route, no tool, nothing in MCP, no setting reaches them (tests per surface: `agent_api/tests_workflows.rs`).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use kagent_core::workflow::budget::{Limits, Scope};
use kagent_core::workflow::{Engine, Run};
use serde::Deserialize;
use serde_json::Value;

use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RaiseBody {
    scope: Scope,
    #[serde(default)]
    requests: Option<u64>,
    #[serde(default)]
    tokens: Option<u64>,
    #[serde(default)]
    minutes: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModelBody {
    model: String,
    #[serde(default)]
    requests: Option<u64>,
    #[serde(default)]
    tokens: Option<u64>,
    #[serde(default)]
    minutes: Option<u64>,
}

fn shape(what: &str, e: serde_json::Error) -> HttpError {
    bad_request(format!("{what}: {e}"))
}

/// `POST /api/runs/:id/tasks/:task/budget {scope: "task" | "run", requests?, tokens?, minutes?}`.
pub fn raise(engine: &Arc<Engine>, id: &str, task: &str, body: &Value) -> Result<Run, HttpError> {
    let b: RaiseBody = serde_json::from_value(body.clone()).map_err(|e| shape("expected {scope: task | run, requests?, tokens?, minutes?}", e))?;
    Ok(engine.raise_budget(id, task, b.scope, Limits { requests: b.requests, tokens: b.tokens, minutes: b.minutes })?)
}

/// `POST /api/runs/:id/tasks/:task/model {model, requests?, tokens?, minutes?}`.
pub fn switch(engine: &Arc<Engine>, id: &str, task: &str, body: &Value) -> Result<Run, HttpError> {
    let b: ModelBody = serde_json::from_value(body.clone()).map_err(|e| shape("expected {model, requests?, tokens?, minutes?}", e))?;
    Ok(engine.switch_model(id, task, &b.model, Limits { requests: b.requests, tokens: b.tokens, minutes: b.minutes })?)
}

pub async fn post_raise(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = raise(&st.runs.engine, &id, &task, &body)?;
    Ok(super::http::redacted(&st, StatusCode::OK, super::http::run_json(&run)))
}

pub async fn post_model(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = switch(&st.runs.engine, &id, &task, &body)?;
    Ok(super::http::redacted(&st, StatusCode::OK, super::http::run_json(&run)))
}
