//! The routes of the owner's list (local-models.md section 12).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::http_error;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

#[derive(Deserialize, Default)]
pub struct PicksQuery {
    #[serde(default)]
    offload: Option<String>,
}

/// `GET /api/local-models/picks[?offload=1]`.
pub async fn list(State(st): State<Arc<AppState>>, Query(q): Query<PicksQuery>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.picks_view(matches!(q.offload.as_deref(), Some("1" | "true"))).await)).into_response())
}

fn text<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str)
}

/// `POST /api/local-models/picks {repo, file?, note?}`.
pub async fn add(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let repo = text(&body, "repo").ok_or_else(|| bad_request("repo required (author/name)"))?;
    st.local_models.pick_add(repo, text(&body, "file"), text(&body, "note").unwrap_or("")).await.map_err(http_error)?;
    Ok((StatusCode::CREATED, Json(json!({"repo": repo}))).into_response())
}

/// `PUT /api/local-models/picks {repo, note}`: the note of a model of the list.
pub async fn note(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let repo = text(&body, "repo").ok_or_else(|| bad_request("repo required"))?;
    st.local_models.pick_note(repo, text(&body, "note").unwrap_or("")).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `DELETE /api/local-models/picks {repo}`.
pub async fn remove(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let repo = text(&body, "repo").ok_or_else(|| bad_request("repo required"))?;
    st.local_models.pick_remove(repo).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/picks/seed`: `{added}`.
pub async fn seed(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let added = st.local_models.pick_seed().map_err(http_error)?;
    Ok((StatusCode::OK, Json(json!({"added": added}))).into_response())
}
