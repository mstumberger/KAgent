//! `POST /api/time/review/confirm`: the page says the review's confirmation is open or closed (time-tracker.md section 13.7.1). Not in
//! `log_http.rs`, which holds the one route that writes to Jira.

use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use kagent_core::audit::remote::RemoteOrigin;
use serde_json::Value;

use crate::server::{ApiResult, HttpError};

/// The body of `POST /api/time/review/confirm`: the page's id for this confirmation (letters, digits and `-`, at most 64) and whether it is
/// open.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmOpen {
    pub id: String,
    pub open: bool,
}

/// The page's confirmation of the review opened or closed (time-tracker.md section 13.7.1): while one is open the desktop tools refuse a
/// click or a key whose window they cannot read. It writes nothing. Taken from KAgent's own page only (the `Origin`, as the log route), so a
/// script with the owner's token cannot close another page's confirmation.
pub async fn confirm(remote: Option<Extension<RemoteOrigin>>, headers: HeaderMap, Json(body): Json<ConfirmOpen>) -> ApiResult<Json<Value>> {
    let origin = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok());
    // A Paired device does what the window can (remote.md section 6.2).
    if remote.is_none() && !(origin.is_some() && crate::socket_ticket::origin_allowed(origin, crate::paths::port())) {
        return Err(HttpError(StatusCode::FORBIDDEN, "not_the_window", "the review's confirmation is told from KAgent's own window only".into()));
    }
    let id = body.id.trim();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(HttpError(StatusCode::BAD_REQUEST, "invalid", "id: letters, digits and - (at most 64)".into()));
    }
    kagent_core::platform::own_window::set_confirm_open(id, body.open);
    Ok(Json(serde_json::json!({"open": body.open, "seconds": kagent_core::platform::own_window::CONFIRM_SECS})))
}
