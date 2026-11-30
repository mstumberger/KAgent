//! The routes of evidence (time-tracker.md section 11.4): the day's evidence, a run, a delete. Owner token; every handler is one call into
//! `Tracker`.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::Value;

use super::run::RunError;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Deserialize)]
pub struct DayQuery {
    /// `YYYY-MM-DD`, local; none: today.
    pub date: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectBody {
    pub date: Option<String>,
}

/// `GET /api/time/evidence?date=`.
pub async fn get(State(st): State<Arc<AppState>>, Query(q): Query<DayQuery>) -> ApiResult<Json<Value>> {
    st.tracker.evidence_view(q.date.as_deref()).map(Json).map_err(bad_request)
}

/// `POST /api/time/evidence/collect {date?}`: 400 for a bad date, 409 while the tracker is off or paused.
pub async fn collect(State(st): State<Arc<AppState>>, body: Option<Json<CollectBody>>) -> ApiResult<Json<Value>> {
    let date = body.and_then(|b| b.0.date);
    match st.tracker.collect_evidence(date.as_deref()).await {
        Ok(v) => Ok(Json(v)),
        Err(RunError::Bad(m)) => Err(bad_request(m)),
        Err(RunError::Refused(m)) => Err(HttpError(axum::http::StatusCode::CONFLICT, "conflict", m)),
    }
}

/// `DELETE /api/time/evidence?date=`: the day's evidence.
pub async fn delete(State(st): State<Arc<AppState>>, Query(q): Query<DayQuery>) -> ApiResult<Json<Value>> {
    st.tracker.delete_evidence(q.date.as_deref()).map(Json).map_err(bad_request)
}
