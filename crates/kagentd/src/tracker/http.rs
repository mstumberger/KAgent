//! The routes of the time tracker (time-tracker.md, api.md). Every handler is one call into `Tracker`, which the tests drive.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::Value;

use crate::server::{bad_request, ApiResult};
use crate::AppState;

/// `GET /api/tracker`: the state, no title and no detail of what is open.
pub async fn get(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.tracker.view().await)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PauseBody {
    /// Minutes; none: until resumed.
    pub minutes: Option<u32>,
}

/// `POST /api/tracker/pause {minutes?}`.
pub async fn pause(State(st): State<Arc<AppState>>, Json(body): Json<PauseBody>) -> ApiResult<Json<Value>> {
    if body.minutes.is_some_and(|m| m == 0 || m > 24 * 60) {
        return Err(bad_request("minutes: 1 to 1440, or none to pause until resumed"));
    }
    st.tracker.pause(body.minutes).await;
    Ok(Json(st.tracker.view().await))
}

/// `POST /api/tracker/resume`.
pub async fn resume(State(st): State<Arc<AppState>>) -> Json<Value> {
    st.tracker.resume().await;
    Json(st.tracker.view().await)
}

#[derive(Deserialize)]
pub struct DayQuery {
    /// `YYYY-MM-DD`, local; none: today.
    pub date: Option<String>,
}

/// `GET /api/tracker/today?date=`: the day's activities, titles included (the owner's own screen).
pub async fn today(State(st): State<Arc<AppState>>, Query(q): Query<DayQuery>) -> ApiResult<Json<Value>> {
    st.tracker.day(q.date.as_deref()).map(Json).map_err(bad_request)
}
