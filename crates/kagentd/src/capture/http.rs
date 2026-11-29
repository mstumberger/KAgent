//! The owner's side (extension.md section 5): the window shows the keys, makes a pairing code and revokes. Bearer token, like the
//! rest of the API; the codes and the keys never come back here.

use std::sync::Arc;
use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::keys::PairError;
use super::Capture;
use crate::server::{not_found, ApiResult, HttpError};
use crate::AppState;

pub fn view(cap: &Capture) -> Value {
    let pairing = cap.keys.pending(SystemTime::now()).map(|at| json!({"expiresAt": DateTime::<Utc>::from(at)}));
    json!({"enabled": cap.enabled(), "keys": cap.keys.list(), "pairing": pairing, "extensionId": super::EXTENSION_ID})
}

pub fn new_code(cap: &Capture) -> Result<Value, HttpError> {
    match cap.keys.new_code(SystemTime::now()) {
        Ok((code, at)) => {
            cap.changed();
            Ok(json!({"code": code, "expiresAt": DateTime::<Utc>::from(at), "ttlSec": super::keys::CODE_TTL.as_secs()}))
        }
        Err(PairError::Locked(s)) => Err(HttpError(StatusCode::TOO_MANY_REQUESTS, "rate_limited", format!("too many wrong codes were typed: pairing is locked for {s} more seconds"))),
        Err(_) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", "no code".into())),
    }
}

pub fn revoke(cap: &Capture, id: &str) -> Result<(), HttpError> {
    match cap.keys.revoke(id) {
        Ok(true) => {
            cap.changed();
            Ok(())
        }
        Ok(false) => Err(not_found(format!("no paired extension with the id {id}"))),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e)),
    }
}

/// `GET /api/extension`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(view(&st.capture)).into_response())
}

/// `POST /api/extension/pairing-code`.
pub async fn pairing_code(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(new_code(&st.capture)?).into_response())
}

/// `DELETE /api/extension/keys/:id`.
pub async fn delete_key(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    revoke(&st.capture, &id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
