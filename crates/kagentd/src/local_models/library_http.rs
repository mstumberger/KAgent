//! The routes of the library (local-models.md section 9): the files, and Add from disk.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult};
use crate::AppState;

#[derive(Deserialize, Default)]
pub struct LibraryQuery {
    #[serde(default)]
    offload: Option<String>,
}

/// `GET /api/local-models/library[?offload=1]`.
pub async fn list(State(st): State<Arc<AppState>>, Query(q): Query<LibraryQuery>) -> ApiResult<Response> {
    st.local_models.notice_gone_files();
    let v = st.local_models.library_view(matches!(q.offload.as_deref(), Some("1" | "true"))).await;
    Ok((StatusCode::OK, Json(v)).into_response())
}

fn path_of(body: &Value) -> Result<&str, crate::server::HttpError> {
    body.get("path").and_then(Value::as_str).filter(|p| !p.trim().is_empty()).ok_or_else(|| bad_request("path required: the full path of a .gguf file or a folder"))
}

/// `POST /api/local-models/library/add {path}`: 200 `{path, found}`.
pub async fn add(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let path = path_of(&body)?;
    let found = st.local_models.add_from_disk(path).map_err(bad_request)?;
    st.local_models.presets_changed();
    Ok((StatusCode::OK, Json(json!({"path": path, "found": found}))).into_response())
}

/// `DELETE /api/local-models/library/add {path}`: 204; the file is not touched.
pub async fn forget(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    st.local_models.forget_from_disk(path_of(&body)?).map_err(crate::server::not_found)?;
    st.local_models.presets_changed();
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `DELETE /api/local-models/library/file {path, sizeMb}`: 204. `sizeMb` is the size the owner was shown.
pub async fn delete_file(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let path = path_of(&body)?;
    let size = body.get("sizeMb").and_then(Value::as_u64).ok_or_else(|| bad_request("sizeMb required: the size the owner was shown"))?;
    st.local_models.delete_file(path, size).await.map_err(super::http::http_error)?;
    st.local_models.presets_changed();
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `DELETE /api/local-models/catalog {id, sizeMb}`: 204. A llama entry of the list: unloaded from the router, then its files deleted
/// (local-models.md section 13B.4). `sizeMb` is the size the owner was shown.
pub async fn remove_catalog(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let id = body.get("id").and_then(Value::as_str).ok_or_else(|| bad_request("id required: an id of the list"))?;
    let size = body.get("sizeMb").and_then(Value::as_u64).ok_or_else(|| bad_request("sizeMb required: the size the owner was shown"))?;
    st.local_models.remove_catalog(id, size).await.map_err(super::http::http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
