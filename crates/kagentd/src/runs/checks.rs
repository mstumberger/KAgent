//! The owner's routes of the check commands (workflows.md section 16.7): approve the commands a waiting run showed, list the
//! approvals, revoke one. Owner routes only: no `/api/agent/*` route, no tool, nothing in MCP, no setting reaches them.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::workflow::checks::ApprovalStore;
use kagent_core::workflow::{Engine, Run};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApproveBody {
    hashes: Vec<String>,
}

/// `POST /api/runs/:id/checks/approve {hashes}`: exactly the set the card showed.
pub fn approve_run(engine: &Arc<Engine>, id: &str, body: &Value) -> Result<Run, HttpError> {
    let b: ApproveBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{hashes: [the hashes of the card]}}: {e}")))?;
    Ok(engine.approve_checks(id, &b.hashes)?)
}

fn store(engine: &Arc<Engine>) -> Result<Arc<ApprovalStore>, HttpError> {
    engine.approvals().ok_or_else(|| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", "check approvals are not available".into()))
}

/// Every approval, newest first.
pub fn list_json(engine: &Arc<Engine>) -> Result<Value, HttpError> {
    let mut all = store(engine)?.list();
    all.sort_by(|a, b| b.approved_at.cmp(&a.approved_at).then(a.id.cmp(&b.id)));
    let rows: Vec<Value> = all.iter().map(|a| json!({"id": a.id, "project": a.project, "name": a.name, "argv": a.argv, "cwd": a.cwd, "timeout": a.timeout, "env": a.env, "files": a.files, "approvedAt": a.approved_at})).collect();
    Ok(json!({"approvals": rows}))
}

pub fn revoke_one(engine: &Arc<Engine>, id: &str) -> Result<(), HttpError> {
    match store(engine)?.revoke(id) {
        Ok(true) => Ok(()),
        Ok(false) => Err(HttpError(StatusCode::NOT_FOUND, "not_found", format!("no approval '{id}'"))),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the approvals could not be saved: {e}"))),
    }
}

pub async fn approve(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = approve_run(&st.runs.engine, &id, &body)?;
    let value = serde_json::to_value(&run).unwrap_or(Value::Null);
    let text = super::http::redact_text(st.services.redact.read().unwrap().as_ref(), &value);
    Ok((StatusCode::OK, [(axum::http::header::CONTENT_TYPE, "application/json")], text).into_response())
}

pub async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(list_json(&st.runs.engine)?).into_response())
}

pub async fn revoke(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    revoke_one(&st.runs.engine, &id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
