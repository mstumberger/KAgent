//! The route of usage (usage.md section 5, api.md section 11).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::Value;

use crate::server::ApiResult;
use crate::AppState;

fn ok_json(v: Value) -> Response {
    (StatusCode::OK, Json(v)).into_response()
}

/// `GET /api/usage`: every provider, with its counters (and, from the limits, its limits).
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    // A key's credit (OpenRouter) is asked for when it is time; the answer comes with the next read.
    st.usage.refresh_credits_in_background();
    Ok(ok_json(st.usage.view()))
}

#[derive(serde::Deserialize)]
pub struct ReportQuery {
    from: String,
    to: String,
}

/// `GET /api/usage/report?from=YYYY-MM-DD&to=YYYY-MM-DD` (usage.md section 13.1).
pub async fn report(State(st): State<Arc<AppState>>, Query(q): Query<ReportQuery>) -> ApiResult<Response> {
    let (from, to) = super::report::range(&q.from, &q.to).map_err(crate::server::bad_request)?;
    Ok(ok_json(st.usage.report(from, to)))
}
