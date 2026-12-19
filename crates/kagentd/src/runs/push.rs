//! The owner's answer to a push card (workflows.md section 30.8, security work): `POST /api/runs/:id/pushes/:task {fingerprint,
//! approve}`. An owner route only: no `/api/agent/*` route, no tool, nothing in MCP, no setting, no rule and no mode reaches it, and the
//! engine pushes only when the facts are still the ones the card showed.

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
struct AnswerBody {
    fingerprint: String,
    approve: bool,
}

/// The answer, checked as the card's.
pub async fn answer(engine: &Arc<Engine>, id: &str, task: &str, body: &Value) -> Result<Run, HttpError> {
    let b: AnswerBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{fingerprint: the card's, approve: true | false}}: {e}")))?;
    Ok(engine.answer_push(id, task, &b.fingerprint, b.approve).await?)
}

/// The owner's answer to a pull request card (section 30.9). Without a forge: 409 with the command to run himself.
pub async fn answer_pull(engine: &Arc<Engine>, id: &str, task: &str, body: &Value) -> Result<Run, HttpError> {
    let b: AnswerBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{fingerprint: the card's, approve: true | false}}: {e}")))?;
    Ok(engine.answer_pull(id, task, &b.fingerprint, b.approve).await?)
}

pub async fn post_pull(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = answer_pull(&st.runs.engine, &id, &task, &body).await?;
    Ok(super::http::redacted(&st, StatusCode::OK, super::http::run_json(&run)))
}

/// The owner reopens a failed push card older than a day (section 30.8): it guards KAgent's window again and its Push is live.
pub async fn post_reopen(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>) -> ApiResult<Response> {
    let run = st.runs.engine.reopen_push(&id, &task)?;
    Ok(super::http::redacted(&st, StatusCode::OK, super::http::run_json(&run)))
}

pub async fn post(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = answer(&st.runs.engine, &id, &task, &body).await?;
    Ok(super::http::redacted(&st, StatusCode::OK, super::http::run_json(&run)))
}
