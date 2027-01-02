//! The routes of the masked secret request (secret-request.md sections 4 and 7). The value comes as raw bytes, so no parser can echo
//! it, and every answer is fixed words. A paired phone gets neither the value's route nor the card's event.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::Refused;
use crate::server::{ApiResult, HttpError};
use crate::AppState;

fn refused((status, why): Refused) -> HttpError {
    let code = match status {
        404 => "not_found",
        400 => "invalid_input",
        503 => "unavailable",
        _ => "internal",
    };
    HttpError(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), code, why.into())
}

/// `POST /api/secret-request/:id`.
pub async fn answer(State(st): State<Arc<AppState>>, Path(id): Path<String>, body: axum::body::Bytes) -> ApiResult<Response> {
    st.secret_requests.answer(&id, &body).map_err(refused)?;
    Ok((StatusCode::OK, Json(json!({"ok": true}))).into_response())
}

/// `DELETE /api/secret-request/:id`.
pub async fn dismiss(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.secret_requests.dismiss(&id).map_err(refused)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /api/agent-secrets`: the names.
pub async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let names = st.secret_requests.list().await.map_err(|_| refused((500, "the keyring did not answer")))?;
    Ok((StatusCode::OK, Json(json!({ "secrets": names.iter().map(|n| json!({"name": n, "ref": format!("secret:{n}")})).collect::<Vec<_>>() }))).into_response())
}

/// `DELETE /api/agent-secrets/:name`.
pub async fn delete(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    st.secret_requests.delete(&name).await.map_err(refused)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
