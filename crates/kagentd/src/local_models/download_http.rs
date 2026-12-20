//! The routes of downloads (local-models.md section 11). A download starts here and nowhere else: this
//! is the owner's click, not a tool.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::http::http_error;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

/// `GET /api/local-models/downloads`.
pub async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(json!({"downloads": st.local_models.download_rows()}))).into_response())
}

/// `POST /api/local-models/downloads {repo, file}`: 202 with `{rows, linked}`: the rows queued (one per shard of a split model) and the
/// shards linked from files already checked (local-models.md section 13B.3).
pub async fn start(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let get = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad_request(format!("{k} required")));
    let (repo, file) = (get("repo")?, get("file")?);
    let started = st.local_models.start_install(&repo, &file).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(started)).into_response())
}

/// `POST /api/local-models/downloads/:id/pause`.
pub async fn pause(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.local_models.pause_download(&id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/downloads/:id/resume`.
pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.local_models.resume_download(&id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `DELETE /api/local-models/downloads/:id`: stop, and delete the partial file.
pub async fn cancel(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.local_models.cancel_download(&id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
