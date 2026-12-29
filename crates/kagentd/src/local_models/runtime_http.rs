//! The routes of the runtimes (local-models.md sections 12 to 14): register a file with Ollama, the llama.cpp router's state, Load
//! and Unload, and a measurement. Each change is the owner's click.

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

fn model_of(body: &Value) -> Result<&str, crate::server::HttpError> {
    body.get("model").and_then(Value::as_str).filter(|m| !m.trim().is_empty()).ok_or_else(|| bad_request("model required: the id of a model of the router"))
}

/// `GET /api/local-models/router`: the router's state and its models (local-models.md section 13.7). Never starts it.
pub async fn router(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.local_models.notice_gone_files();
    Ok((StatusCode::OK, Json(st.local_models.router_view().await)).into_response())
}

/// `POST /api/local-models/router/load {model}`: 202 once the router was asked to load it.
pub async fn load(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    st.local_models.router_load(model_of(&body)?).await.map_err(http_error)?;
    Ok(StatusCode::ACCEPTED.into_response())
}

/// `POST /api/local-models/router/unload {model}`: 204 once the model's process ended.
pub async fn unload(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    st.local_models.router_unload(model_of(&body)?).await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/router/start`: 204 once it runs.
pub async fn start(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.local_models.router_start().await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/router/stop {force?}`: 204 once it ended.
pub async fn stop(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    st.local_models.router_stop(body.get("force").and_then(Value::as_bool).unwrap_or(false)).await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/router/restart`: 200 `{waiting}`.
pub async fn restart(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.router_restart().await.map_err(http_error)?)).into_response())
}

/// `POST /api/local-models/router/free`: 200 `{unloaded, failed}`.
pub async fn free(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.router_free().await.map_err(http_error)?)).into_response())
}

/// `POST /api/local-models/library/measure {path}`: 200 with the measurement.
pub async fn measure(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let m = st.local_models.measure_now(path_of(&body)?).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(json!(m))).into_response())
}

fn service_of(body: &Value) -> Result<&str, crate::server::HttpError> {
    body.get("service").and_then(Value::as_str).filter(|m| !m.trim().is_empty()).ok_or_else(|| bad_request("service required: the id of a service of Strata"))
}

/// `GET /api/local-models/strata`: Strata's saved services (local-models.md section 13H.2).
pub async fn strata(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.local_models.strata_view().await.map_err(http_error)?).into_response())
}

/// `POST /api/local-models/strata/{what}`: `start`, `restart`, `add` 202; `stop`, `free` 204; `plan` 200.
pub async fn strata_do(State(st): State<Arc<AppState>>, axum::extract::Path(what): axum::extract::Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let lm = &st.local_models;
    let code = match what.as_str() {
        "start" => lm.strata_start(service_of(&body)?).await.map(|_| StatusCode::ACCEPTED),
        "restart" => lm.strata_restart(service_of(&body)?).await.map(|_| StatusCode::ACCEPTED),
        "stop" => lm.strata_stop(service_of(&body)?).await.map(|_| StatusCode::NO_CONTENT),
        "free" => lm.strata_free(service_of(&body)?).await.map(|_| StatusCode::NO_CONTENT),
        "add" => lm.strata_add(&body).await.map(|_| StatusCode::ACCEPTED),
        "plan" => return Ok(Json(lm.strata_plan(&body).await.map_err(http_error)?).into_response()),
        _ => return Err(crate::server::not_found("no such action of Strata".to_string())),
    };
    Ok(code.map_err(http_error)?.into_response())
}
