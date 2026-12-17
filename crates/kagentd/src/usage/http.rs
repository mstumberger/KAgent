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
    // A quota endpoint is asked when its last answer is old; the answer comes with the next read (usage.md section 15.2).
    st.usage.quota_looked();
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

#[derive(serde::Deserialize)]
pub struct RefreshBody {
    provider: String,
}

/// `POST /api/usage/refresh {provider}`: ask the provider's quota endpoint now, at most every 30 seconds (usage.md section 15.6).
pub async fn refresh(State(st): State<Arc<AppState>>, Json(body): Json<RefreshBody>) -> ApiResult<Response> {
    if st.providers.provider(&body.provider).is_none() {
        return Err(crate::server::not_found("no provider with that id"));
    }
    Ok(match st.usage.ask_quota(&body.provider, super::schedule::Reason::Refresh) {
        super::quota::Asked::Started => ok_json(serde_json::json!({"asked": true})),
        super::quota::Asked::Wait(s) => ok_json(serde_json::json!({"asked": false, "waitSeconds": s})),
        super::quota::Asked::Never => return Err(crate::server::bad_request("this provider has no quota endpoint, no key, or is off".to_string())),
    })
}
