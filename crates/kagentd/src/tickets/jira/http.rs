//! The owner's routes of the Jira mirror (tickets.md section 16.3). The owner's token got the request here (`server::guard_api`: an agent
//! token is 403, a capture key never reaches `/api`); the two writes also take only a request from KAgent's own page. The work is in
//! `ops.rs`.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use kagent_core::audit::remote::RemoteOrigin;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::ops::{Env, MirrorError};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

pub(super) fn status_of(e: MirrorError) -> HttpError {
    let conflict = |code: &'static str, m: String| HttpError(StatusCode::CONFLICT, code, m);
    match e {
        MirrorError::Off => HttpError(StatusCode::FORBIDDEN, "mirror_off", "mirroring to Jira is off: Settings -> Time tracker -> Jira -> Mirror tickets to Jira".into()),
        MirrorError::Busy => conflict("busy", "a mirror of this ticket is already running".into()),
        MirrorError::Already(k) => conflict("already_mirrored", format!("this ticket is already mirrored as {k}: one issue per ticket")),
        MirrorError::NotMirrored => conflict("not_mirrored", "this ticket is not mirrored to Jira".into()),
        MirrorError::Changed => conflict("changed", "the ticket or the mirror's setting changed since you looked; look again".into()),
        MirrorError::RemoteChanged => conflict("remote_changed", "the issue changed in Jira since you looked; look again".into()),
        MirrorError::SiteChanged => conflict("site_changed", "the Jira target is not the one you confirmed or the one this ticket was mirrored to".into()),
        MirrorError::NotOurs(k) => conflict("not_ours", format!("{k} is not this ticket's issue: it does not carry the ticket's label, or it is of another project; nothing was sent")),
        MirrorError::Unsupported => conflict("unsupported", "this backend cannot: create or edit an issue (use REST)".into()),
        MirrorError::Jira(j) => crate::tracker::worklog::http::jira_error(j),
        MirrorError::Ticket(t) => t.into(),
    }
}

/// The request came from KAgent's own page: a browser writes `Origin` itself and a page's script cannot change it (the check of the log
/// route, time-tracker.md section 13.3 step 1). Not a proof of the owner: his token is. A Paired device does what the window can (remote.md
/// section 6.2): the bearer check made its origin, and the callers ask for that first.
fn from_the_window(headers: &HeaderMap) -> bool {
    let origin = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok());
    origin.is_some() && crate::socket_ticket::origin_allowed(origin, crate::paths::port())
}

fn body<T: DeserializeOwned>(v: Value, shape: &str) -> Result<T, HttpError> {
    serde_json::from_value(v).map_err(|e| HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("{shape}: {e}")))
}

/// The mirror's environment, read now.
fn env(st: &AppState) -> Env {
    let redactor = st.services.redact.read().unwrap().clone();
    Env {
        hub: st.tracker.jira(),
        jira: st.tracker.config().jira,
        mirror: st.settings.read().unwrap().jira_mirror(),
        redact: Box::new(move |t: &str| redactor.as_ref().map_or_else(|| t.to_string(), |f| f(t))),
        audit: Some(st.audit.clone()),
    }
}

/// `GET /api/tickets/:key/jira`.
pub async fn get(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> ApiResult<Response> {
    Ok(Json(st.tickets.jira_view(&key, &env(&st)).await.map_err(status_of)?).into_response())
}

/// `GET /api/tickets/:key/jira/remote`: a read, changes nothing.
pub async fn remote(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> ApiResult<Response> {
    Ok(Json(st.tickets.jira_remote(&key, &env(&st)).await.map_err(status_of)?).into_response())
}

/// `POST /api/tickets/:key/jira/create`: the owner's Confirm.
pub async fn create(State(st): State<Arc<AppState>>, Path(key): Path<String>, remote: Option<Extension<RemoteOrigin>>, headers: HeaderMap, Json(v): Json<Value>) -> ApiResult<Response> {
    if remote.is_none() && !from_the_window(&headers) {
        return Err(HttpError(StatusCode::FORBIDDEN, "not_the_window", "a ticket is mirrored to Jira from KAgent's own window only".into()));
    }
    if !st.settings.read().unwrap().jira_mirror().enabled {
        return Err(status_of(MirrorError::Off));
    }
    let req: super::ops::CreateReq = body(v, "a create is {digest, site}")?;
    let t = st.tickets.jira_create(&key, &req, &env(&st)).await.map_err(status_of)?;
    Ok(Json(crate::tickets::http::ticket_json(&t)).into_response())
}

/// `POST /api/tickets/:key/jira/update`: the owner's Confirm after he read the difference.
pub async fn update(State(st): State<Arc<AppState>>, Path(key): Path<String>, remote: Option<Extension<RemoteOrigin>>, headers: HeaderMap, Json(v): Json<Value>) -> ApiResult<Response> {
    if remote.is_none() && !from_the_window(&headers) {
        return Err(HttpError(StatusCode::FORBIDDEN, "not_the_window", "a ticket is mirrored to Jira from KAgent's own window only".into()));
    }
    if !st.settings.read().unwrap().jira_mirror().enabled {
        return Err(status_of(MirrorError::Off));
    }
    let req: super::ops::UpdateReq = body(v, "an update is {digest, site, remoteDigest}")?;
    let t = st.tickets.jira_update(&key, &req, &env(&st)).await.map_err(status_of)?;
    Ok(Json(crate::tickets::http::ticket_json(&t)).into_response())
}
