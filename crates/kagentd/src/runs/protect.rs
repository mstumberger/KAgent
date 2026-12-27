//! The owner protects more paths of a run (workflows.md section 31.1, security work). It is the owner's route and it only adds: no
//! `/api/agent/*` route, no tool, nothing in MCP, no setting reaches it, and there is no route that takes a protection away.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use kagent_core::workflow::{Engine, Run};
use serde::Deserialize;
use serde_json::Value;

use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProtectBody {
    patterns: Vec<String>,
}

/// `POST /api/runs/:id/protect {patterns}`.
pub async fn add(engine: &Arc<Engine>, id: &str, body: &Value) -> Result<Run, HttpError> {
    let b: ProtectBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{patterns: [...]}}: {e}")))?;
    Ok(engine.protect_add(id, &b.patterns).await?)
}

pub async fn post(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = add(&st.runs.engine, &id, &body).await?;
    Ok(super::http::redacted(&st, StatusCode::OK, super::http::run_view(&st, &run)))
}
