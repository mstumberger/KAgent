//! `/api/remote` (api.md section 34): reading the state, and what only the owner's click at the machine does: the settings, the Gateway key
//! and the pairing code. The key is in no answer; the code is in one, that of the click that made it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use kagent_core::audit::remote::RemoteOrigin;
use kagent_core::remote::pair::CODE_SECS;
use kagent_core::remote::step_up::Now;
use serde_json::{json, Value};

use super::door::{slow_down, Refusal};
use super::revoke::NotRevoked;
use super::save::NotSaved;
use super::step_up::Ask;
use super::{qr, Remote};
use crate::server::{bad_request, not_found, ApiResult, HttpError};

/// The routes, relative to `/api`; the caller puts them behind `guard_api`.
pub fn routes<S: Clone + Send + Sync + 'static>(remote: Arc<Remote>) -> Router<S> {
    Router::new()
        .route("/remote", get(view))
        .route("/remote/devices", get(devices))
        .route("/remote/devices/{id}", delete(revoke_device))
        .route("/remote/settings", put(settings))
        .route("/remote/key", post(issue).delete(revoke))
        .route("/remote/step-up/challenge", post(challenge))
        .route("/remote/pairing-code", post(make_code).delete(delete_code))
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

async fn view(State(remote): State<Arc<Remote>>, origin: Option<Extension<RemoteOrigin>>) -> Json<Value> {
    Json(remote.view_for(origin.as_ref().map(|o| o.device.as_str())).await)
}

async fn devices(State(remote): State<Arc<Remote>>, origin: Option<Extension<RemoteOrigin>>) -> Json<Value> {
    Json(json!({"devices": remote.devices_view(origin.as_ref().map(|o| o.device.as_str()))}))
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
    let stopped = remote.revoke_key().await.map_err(failed)?.ok_or_else(|| not_found("there is no Gateway key"))?;
    Ok(Json(json!({"stoppedTurns": stopped.turns, "stoppedRuns": stopped.runs})))
}

/// The one change of remote access a phone can make too: any device, itself included, without a Step-up (remote.md section 10.1).
async fn revoke_device(State(remote): State<Arc<Remote>>, Path(id): Path<String>, by: Option<Extension<RemoteOrigin>>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let by = by.map(|Extension(by)| by);
    if by.is_none() {
        window_only(&headers)?;
    }
    let asker = by.clone().unwrap_or_default();
    let stopped = remote.revoke_device(id.clone(), by).await.map_err(|why| match why {
        NotRevoked::Unknown => not_found("no such phone is paired"),
        NotRevoked::AskerIsOut => Refusal::Revoked { id: asker.device, name: asker.name }.error(),
        NotRevoked::NotWritten(why) => failed(format!("the phone is out, but the list of phones could not be written and it would be back after a restart: end the Gateway key ({why})")),
    })?;
    Ok(Json(json!({"revoked": id, "stoppedTurns": stopped.turns, "stoppedRuns": stopped.runs})))
}

/// A phone asks what it is to sign (remote.md section 9.3). Nobody else has a Step-up key.
async fn challenge(State(remote): State<Arc<Remote>>, by: Option<Extension<RemoteOrigin>>, Json(ask): Json<Value>) -> ApiResult<Response> {
    let Some(Extension(by)) = by else { return Err(HttpError(StatusCode::FORBIDDEN, "forbidden", "this is asked by a paired phone only".into())) };
    let now = Now::read();
    if let Some(seconds) = remote.slowed(&by.device, now.wall) {
        return Ok(slow_down(seconds));
    }
    let ask = serde_json::from_value::<Ask>(ask).map_err(|_| bad_request("a challenge is asked with {kind: approval, requestId, decision} or {kind: request, method, target, bodySha256}"))?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(remote.challenge(ask, &by, now)?)).into_response())
}

async fn make_code(State(remote): State<Arc<Remote>>, headers: HeaderMap) -> ApiResult<Response> {
    window_only(&headers)?;
    // A task of its own: a window that goes away in the middle leaves no listener open without its code.
    let making = remote.clone();
    let made = tokio::spawn(async move { making.make_code().await }).await.map_err(|_| failed("no pairing code was made".into()))?;
    let made = made.map_err(|sentence| HttpError(StatusCode::CONFLICT, "conflict", sentence))?;
    let Some(qr) = qr::matrix(&made.payload) else {
        remote.delete_code();
        return Err(failed("no pairing code was made: it does not fit a QR code".into()));
    };
    let body = Json(json!({"payload": made.payload, "qr": qr, "expiresAt": made.expires_at, "ttlSec": CODE_SECS}));
    Ok(([(header::CACHE_CONTROL, "no-store")], body).into_response())
}

async fn delete_code(State(remote): State<Arc<Remote>>, headers: HeaderMap) -> ApiResult<StatusCode> {
    window_only(&headers)?;
    remote.delete_code();
    Ok(StatusCode::NO_CONTENT)
}
