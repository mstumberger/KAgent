//! `POST /api/time/review/confirm`: the page says the review's confirmation is open or closed (time-tracker.md section 13.7.1). Not in
//! `log_http.rs`, which holds the one route that writes to Jira.

use axum::Json;
use serde_json::Value;

/// The body of `POST /api/time/review/confirm`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmOpen {
    pub open: bool,
}

/// The page's confirmation of the review opened or closed (time-tracker.md section 13.7.1): while it is open the desktop tools refuse a click
/// or a key whose window they cannot read. It writes nothing; the owner's token got the request here.
pub async fn confirm(Json(body): Json<ConfirmOpen>) -> Json<Value> {
    kagent_core::platform::own_window::set_confirm_open(body.open);
    Json(serde_json::json!({"open": body.open, "seconds": kagent_core::platform::own_window::CONFIRM_SECS}))
}
