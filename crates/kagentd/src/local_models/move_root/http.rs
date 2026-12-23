//! The routes of the Move (models-folder.md section 8.1, api.md section 9.1). They sit only in the owner's group of `server.rs` (an agent
//! token gets 403 there); no tool, agent route, MCP route, workflow or hook reaches them. The start takes a `MoveClick`, which only this
//! file (and the tests) can make.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::super::http::http_error;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

/// The owner's click on Move.
pub struct MoveClick(());

#[cfg(test)]
pub(crate) fn test_click() -> MoveClick {
    MoveClick(())
}

/// What else in the daemon writes into the models folder or reads from it: a training run, an OCR install.
pub fn daemon_busy(st: &AppState) -> Option<String> {
    if st.training.live_id().is_some() {
        return Some("a training run is going: pause or cancel it first".into());
    }
    if matches!(*st.ocr.phase.lock().unwrap(), crate::ocr::install::Phase::Unpacking | crate::ocr::install::Phase::Pulling | crate::ocr::install::Phase::Verifying) {
        return Some("the OCR model is being installed: wait for it to end".into());
    }
    None
}

/// `GET /api/local-models/folder/move`: the plan.
pub async fn plan(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.move_view(daemon_busy(&st)).await)).into_response())
}

/// `POST /api/local-models/folder/move {planId}`: 202 `{id}`.
pub async fn start(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let plan_id = body.get("planId").and_then(Value::as_str).ok_or_else(|| bad_request("planId required: the id of the plan the owner saw"))?;
    if let Some(why) = daemon_busy(&st) {
        return Err(http_error(super::super::pull::Refusal::Conflict(why)));
    }
    let id = st.local_models.move_start(MoveClick(()), plan_id).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `GET /api/local-models/folder/move/status`.
pub async fn status(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.move_status())).into_response())
}

/// `POST /api/local-models/folder/move/cancel`: 204; 409 when none runs.
pub async fn cancel(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.local_models.move_cancel().map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
