//! `/api/remote/key` (api.md section 34): the owner's click at the machine makes the Gateway key and ends it. The key is in no answer.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};

use super::Remote;
use crate::server::{not_found, ApiResult, HttpError};

/// The routes, relative to `/api`; the caller puts them behind `guard_api`.
pub fn routes<S: Clone + Send + Sync + 'static>(remote: Arc<Remote>) -> Router<S> {
    Router::new().route("/remote/key", post(issue).delete(revoke)).with_state(remote)
}

/// The owner's window and nobody else. A phone sends no `Origin`, so it fails here too, behind its class (`class.rs`).
fn window_only(headers: &HeaderMap) -> ApiResult<()> {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some() && crate::socket_ticket::origin_allowed(origin, crate::paths::port()) {
        return Ok(());
    }
    Err(HttpError(StatusCode::FORBIDDEN, "not_the_window", "remote access is changed from KAgent's own window only".into()))
}

fn failed(why: String) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", why)
}

async fn issue(State(remote): State<Arc<Remote>>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    window_only(&headers)?;
    remote.issue_key().map_err(failed)?;
    Ok(Json(json!({"key": {"issued": remote.key.exists(), "issuedAt": remote.key.issued_at()}})))
}

async fn revoke(State(remote): State<Arc<Remote>>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    window_only(&headers)?;
    if !remote.revoke_key().map_err(failed)? {
        return Err(not_found("there is no Gateway key"));
    }
    // Stopping the work a device started comes with the revoke of a device (remote.md section 10.2).
    Ok(Json(json!({"stoppedTurns": 0, "stoppedRuns": 0})))
}
