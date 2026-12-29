//! `POST /api/time/day/{date}/log` (time-tracker.md section 13.3): the one route that writes to Jira. The owner's token got it here
//! (`server::guard_api`); it also takes only a request from KAgent's own page, then hands it to `Tracker::time_log`.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use kagent_core::audit::remote::RemoteOrigin;
use serde_json::Value;

use super::http::jira_error;
use super::log::{LogError, LogRequest};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

/// The request came from KAgent's own page: a browser writes `Origin` itself and a page's script cannot change it. A program that holds the
/// owner's token can send any header, so this keeps scripts and other pages out and is not a proof of the owner.
pub fn from_the_window(headers: &HeaderMap, port: u16) -> bool {
    let origin = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok());
    origin.is_some() && crate::socket_ticket::origin_allowed(origin, port)
}

pub fn status_of(e: LogError) -> HttpError {
    match e {
        LogError::Off => HttpError(StatusCode::FORBIDDEN, "logging_off", "logging to Jira is off: switch it on in Settings -> Time tracker -> Jira -> Logging to Jira".into()),
        LogError::Bad(m) => HttpError(StatusCode::BAD_REQUEST, "invalid", m),
        LogError::Busy => HttpError(StatusCode::CONFLICT, "busy", "a log of this day is already running".into()),
        LogError::Conflict => HttpError(StatusCode::CONFLICT, "conflict", "the file changed on disk; reload the day".into()),
        LogError::Changed(m) => HttpError(StatusCode::CONFLICT, "changed", m),
        LogError::OverCap(m) => HttpError(StatusCode::BAD_REQUEST, "over_cap", m),
        LogError::SiteChanged => HttpError(StatusCode::CONFLICT, "site_changed", "the Jira settings changed since you confirmed; review again".into()),
        LogError::Jira(j) => jira_error(j),
    }
}

/// The owner's click: log, update or delete the confirmed rows of one day.
pub async fn post(State(st): State<Arc<AppState>>, Path(date): Path<String>, remote: Option<Extension<RemoteOrigin>>, headers: HeaderMap, Json(body): Json<LogRequest>) -> ApiResult<Json<Value>> {
    // A Paired device does what the window can (remote.md section 6.2): the bearer check made this origin.
    if remote.is_none() && !from_the_window(&headers, crate::paths::port()) {
        return Err(HttpError(StatusCode::FORBIDDEN, "not_the_window", "worklogs are logged from KAgent's own window only".into()));
    }
    st.tracker.time_log(&date, body, Some(st.audit.as_ref())).await.map(Json).map_err(status_of)
}
