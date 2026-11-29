//! The routes of the runtimes (local-models.md sections 12 to 14): register a file with Ollama, a llama-server
//! on demand, and a measurement. Each is the owner's click.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::http::http_error;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

fn path_of(body: &Value) -> Result<&str, crate::server::HttpError> {
    body.get("path").and_then(Value::as_str).filter(|p| !p.trim().is_empty()).ok_or_else(|| bad_request("path required: the file in the library"))
}

/// `POST /api/local-models/library/ollama {path, name?}`: 200 `{name}`.
pub async fn register(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let name = st.local_models.register_ollama(path_of(&body)?, body.get("name").and_then(Value::as_str)).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(json!({"name": name}))).into_response())
}

/// `DELETE /api/local-models/library/ollama {path}`: 204; the file stays.
pub async fn unregister(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    st.local_models.unregister_ollama(path_of(&body)?).await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/library/serve {path, offload?}`: 202 with the server's state.
pub async fn serve(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let offload = body.get("offload").and_then(Value::as_bool).unwrap_or(false);
    let v = st.local_models.start_server(path_of(&body)?, offload).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(v)).into_response())
}

/// `DELETE /api/local-models/library/serve`: 204.
pub async fn stop(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.local_models.stop_server().await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/library/measure {path}`: 200 with the measurement.
pub async fn measure(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let m = st.local_models.measure_now(path_of(&body)?).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(json!(m))).into_response())
}
