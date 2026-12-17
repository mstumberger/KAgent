//! The four routes a capture key reaches (extension.md section 4), behind `auth::capture_auth`, and `POST /api/capture/pair`.
//! `server.rs` mounts `routes()` beside the nested API, so a path that is not one of these never sees a capture key.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::auth::{capture_auth, Authed, PairOrigin};
use super::input::CaptureIn;
use super::keys::PairError;
use super::Capture;
use crate::server::{bad_request, ApiResult, HttpError};

/// The body of `POST /api/capture` may hold an 8 MB image as base64; every other route keeps the router's 2 MiB.
pub const CAPTURE_BODY_BYTES: usize = 12 * 1024 * 1024;

pub fn routes<S: Clone + Send + Sync + 'static>(cap: Arc<Capture>) -> Router<S> {
    Router::new()
        .route("/api/capture/pair", post(pair).options(options))
        .route("/api/capture", post(capture).options(options).layer(DefaultBodyLimit::max(CAPTURE_BODY_BYTES)))
        .route("/api/capture/projects", get(projects).options(options))
        .route("/api/capture/{id}", get(state).options(options))
        .layer(axum::middleware::from_fn_with_state(cap.clone(), capture_auth))
        .layer(Extension(cap))
}

/// The preflight is answered by the middleware before it gets here; this keeps the method allowed.
async fn options() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// A JSON body, with the daemon's error shape for what is not one.
pub fn parse<T: for<'de> Deserialize<'de>>(body: &Bytes, what: &str) -> ApiResult<T> {
    serde_json::from_slice(body).map_err(|e| bad_request(format!("{what}: {e}")))
}

pub fn rate_limited(secs: u64, what: &str) -> Response {
    let body = json!({"error": {"code": "rate_limited", "message": format!("{what}: wait {secs} seconds and try again"), "retryAfterSec": secs}});
    let mut res = (StatusCode::TOO_MANY_REQUESTS, [(header::CONTENT_TYPE, "application/json")], body.to_string()).into_response();
    if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
        res.headers_mut().insert(header::RETRY_AFTER, v);
    }
    res
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PairIn {
    code: String,
    extension_id: String,
    #[serde(default)]
    name: Option<String>,
}

/// `POST /api/capture/pair {code, extensionId, name?}` -> `{key, id, name, extensionId}`. The only answer that holds a key.
async fn pair(Extension(cap): Extension<Arc<Capture>>, Extension(origin): Extension<PairOrigin>, body: Bytes) -> ApiResult<Response> {
    let input: PairIn = parse(&body, "pairing is {code, extensionId, name?}")?;
    if input.extension_id != origin.0 {
        return Err(HttpError(StatusCode::FORBIDDEN, "origin_refused", "extensionId must be the extension that sends this request".into()));
    }
    match cap.keys.pair(&input.code, &input.extension_id, input.name.as_deref().unwrap_or(""), SystemTime::now()) {
        Ok((key, view)) => {
            cap.changed();
            Ok(Json(json!({"key": key, "id": view.id, "name": view.name, "extensionId": view.extension_id})).into_response())
        }
        Err(PairError::Locked(s)) => Ok(rate_limited(s, "too many wrong codes")),
        Err(PairError::Wrong) => Err(HttpError(StatusCode::FORBIDDEN, "wrong_code", "the code is wrong or has expired: show a new one in Settings -> Browser".into())),
        Err(PairError::Full) => Err(HttpError(StatusCode::CONFLICT, "conflict", format!("{} extensions are paired: revoke one in Settings -> Browser", super::keys::MAX_KEYS))),
        Err(PairError::Failed(e)) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e)),
    }
}

/// `GET /api/capture/projects`: names only.
async fn projects(Extension(cap): Extension<Arc<Capture>>) -> ApiResult<Response> {
    let names: Vec<String> = cap.world.projects().await.into_iter().map(|p| p.name).collect();
    Ok(Json(json!({"projects": names, "inbox": "Inbox", "brain": cap.world.brain()})).into_response())
}

/// `POST /api/capture`: the actions of section 6.3. 201 for a new capture, 200 for a retry of one (same `clientId`).
async fn capture(Extension(cap): Extension<Arc<Capture>>, Extension(Authed(key)): Extension<Authed>, body: Bytes) -> ApiResult<Response> {
    if let Err(secs) = cap.rate.take(&key.id, Instant::now()) {
        return Ok(rate_limited(secs, "30 captures a minute"));
    }
    let input: CaptureIn = parse(&body, "a capture is {kind, title, url, selection?, markdown?, blocks?, note?, project?, labels?, action?}")?;
    let checked = input.check()?;
    let (item, fresh) = super::act::run(&cap, &key, checked).await?;
    Ok((if fresh { StatusCode::CREATED } else { StatusCode::OK }, Json(super::act::answer(&item))).into_response())
}

/// `GET /api/capture/:id`: what this key created; another key's capture is 404.
async fn state(Extension(cap): Extension<Arc<Capture>>, Extension(Authed(key)): Extension<Authed>, axum::extract::Path(id): axum::extract::Path<String>) -> ApiResult<Response> {
    match cap.items.get(&key.id, &id) {
        Some(item) => Ok(Json(super::act::state(&cap, &item)).into_response()),
        None => Err(crate::server::not_found("no such capture")),
    }
}
