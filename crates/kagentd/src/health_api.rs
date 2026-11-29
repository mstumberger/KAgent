//! `GET /api/health` and `POST /api/health/scan` (docs/specs/health.md section 5): the last report, and
//! a new scan. The fix goes through `POST /api/ui/tools/health/call`, so it asks like any call.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::AppState;

/// One scan at a time: a second request waits for the first and gets its report.
static SCANNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn get_last() -> Response {
    Json(json!({"report": kagent_core::health::last_report(), "scanning": SCANNING.try_lock().is_err()})).into_response()
}

pub async fn post_scan(State(st): State<Arc<AppState>>) -> Response {
    let started = chrono::Utc::now();
    let _one = SCANNING.lock().await;
    // A scan that finished while this request waited is the answer.
    if let Some(r) = kagent_core::health::last_report().filter(|r| chrono::DateTime::parse_from_rfc3339(&r.scanned_at).is_ok_and(|t| t > started)) {
        return Json(json!({"report": r})).into_response();
    }
    let mut ctx = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(60), 24_000);
    ctx.services = Some(st.services.clone());
    Json(json!({"report": kagent_core::health::scan(&ctx).await})).into_response()
}
