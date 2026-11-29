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

/// `POST /api/tracker/record-now`: record outside the work hours until midnight.
pub async fn record_now(State(st): State<Arc<AppState>>) -> Json<Value> {
    st.tracker.record_now().await;
    Json(st.tracker.view().await)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForgetBody {
    pub minutes: u32,
}

/// `POST /api/tracker/forget {minutes}`: "forget the last N minutes".
pub async fn forget(State(st): State<Arc<AppState>>, Json(body): Json<ForgetBody>) -> ApiResult<Json<Value>> {
    st.tracker.forget(body.minutes).await.map(Json).map_err(bad_request)
}

#[derive(Deserialize)]
pub struct ConfirmQuery {
    #[serde(default)]
    pub confirm: bool,
}

/// `DELETE /api/tracker/activities?confirm=true`: delete everything.
pub async fn delete_all(State(st): State<Arc<AppState>>, Query(q): Query<ConfirmQuery>) -> ApiResult<Json<Value>> {
    st.tracker.delete_all(q.confirm).await.map(Json).map_err(bad_request)
}

/// `DELETE /api/tracker/activities/{id}`: 404 when there is none.
pub async fn delete_one(State(st): State<Arc<AppState>>, axum::extract::Path(id): axum::extract::Path<i64>) -> ApiResult<Json<Value>> {
    match st.tracker.delete(id).await.map_err(bad_request)? {
        true => Ok(Json(serde_json::json!({"deleted": id}))),
        false => Err(crate::server::not_found(format!("no activity {id}"))),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CurrentBody {
    pub ticket: Option<String>,
}

/// `PUT /api/tracker/current {ticket}`: the owner sets the current ticket (`null` clears it).
pub async fn put_current(State(st): State<Arc<AppState>>, Json(body): Json<CurrentBody>) -> ApiResult<Json<Value>> {
    st.tracker.set_current(body.ticket.as_deref()).map_err(bad_request)?;
    Ok(Json(st.tracker.view().await))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerBody {
    pub id: String,
    pub answer: String,
}

/// `POST /api/tracker/answer {id, answer}`: the answer to the open question (`switch`, `stay`, `notwork`).
pub async fn answer(State(st): State<Arc<AppState>>, Json(body): Json<AnswerBody>) -> ApiResult<Json<Value>> {
    st.tracker.answer(&body.id, &body.answer).map(Json).map_err(bad_request)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReminderBody {
    pub rule: String,
    pub answer: String,
}

/// `POST /api/tracker/reminder {rule, answer}`: the answer to a break reminder (`done`, `snooze`, `notnow`).
pub async fn reminder(State(st): State<Arc<AppState>>, Json(body): Json<ReminderBody>) -> ApiResult<Json<Value>> {
    st.tracker.reply(&body.rule, &body.answer).map(Json).map_err(bad_request)
}

/// `GET /api/tracker/ticket/{key}?date=`: what a ticket got on a day (no title).
pub async fn ticket(State(st): State<Arc<AppState>>, axum::extract::Path(key): axum::extract::Path<String>, Query(q): Query<DayQuery>) -> ApiResult<Json<Value>> {
    st.tracker.ticket_day(&key, q.date.as_deref()).map(Json).map_err(bad_request)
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
