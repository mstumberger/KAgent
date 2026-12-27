//! `/api/remote` (api.md section 34): reading the state, and what only the owner's click at the machine does: the settings and the Gateway
//! key. The key is in no answer.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::save::NotSaved;
use super::Remote;
use crate::server::{bad_request, not_found, ApiResult, HttpError};

/// The routes, relative to `/api`; the caller puts them behind `guard_api`.
pub fn routes<S: Clone + Send + Sync + 'static>(remote: Arc<Remote>) -> Router<S> {
    Router::new()
        .route("/remote", get(view))
        .route("/remote/settings", put(settings))
        .route("/remote/key", post(issue).delete(revoke))
        .with_state(remote)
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

async fn view(State(remote): State<Arc<Remote>>) -> Json<Value> {
    Json(remote.view().await)
}

async fn settings(State(remote): State<Arc<Remote>>, headers: HeaderMap, Json(patch): Json<Value>) -> ApiResult<Json<Value>> {
    window_only(&headers)?;
    let start_again = remote.save(patch).map_err(|e| match e {
        NotSaved::Refused(sentence) => bad_request(sentence),
        NotSaved::Failed(why) => failed(why),
    })?;
    if start_again {
        remote.apply_unit().await;
    }
    Ok(Json(remote.view().await))
}

async fn issue(State(remote): State<Arc<Remote>>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    window_only(&headers)?;
    remote.issue_key().map_err(failed)?;
    // systemd left a Gateway stopped that ended with 22 or 24.
    if remote.is_on() {
        remote.apply_unit().await;
    }
    Ok(Json(remote.view().await))
}

async fn revoke(State(remote): State<Arc<Remote>>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    window_only(&headers)?;
    if !remote.revoke_key().map_err(failed)? {
        return Err(not_found("there is no Gateway key"));
    }
    // Stopping the work a device started comes with the revoke of a device (remote.md section 10.2).
    Ok(Json(json!({"stoppedTurns": 0, "stoppedRuns": 0})))
}
