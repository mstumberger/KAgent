//! The routes of the Time view and of the Jira reads (time-tracker.md section 12.6). Owner token. No route here writes to Jira: the writes
//! of a backend are not reachable from this crate's routes (a test reads the sources).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{json, Value};

use super::Row;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::tracker::jira::JiraError;
use crate::AppState;

#[derive(Deserialize)]
pub struct DateQuery {
    pub date: Option<String>,
    pub month: Option<String>,
    pub key: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

/// `GET /api/time/day?date=`.
pub async fn get_day(State(st): State<Arc<AppState>>, Query(q): Query<DateQuery>) -> ApiResult<Json<Value>> {
    st.tracker.time_day(q.date.as_deref()).map(Json).map_err(bad_request)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveBody {
    pub date: String,
    pub version: String,
    pub rows: Vec<Row>,
}

/// `PUT /api/time/day {date, version, rows}`: 409 when the file changed since it was read.
pub async fn put_day(State(st): State<Arc<AppState>>, Json(body): Json<SaveBody>) -> ApiResult<Json<Value>> {
    match st.tracker.time_save_day(&body.date, &body.version, body.rows) {
        Ok(v) => Ok(Json(v)),
        Err(m) if m == "conflict" => Err(HttpError(StatusCode::CONFLICT, "conflict", "the file changed on disk; reload the day".into())),
        Err(m) => Err(bad_request(m)),
    }
}

/// `GET /api/time/month?month=YYYY-MM`.
pub async fn get_month(State(st): State<Arc<AppState>>, Query(q): Query<DateQuery>) -> ApiResult<Json<Value>> {
    let month = q.month.unwrap_or_else(|| chrono::Local::now().format("%Y-%m").to_string());
    st.tracker.time_month(&month).map(Json).map_err(bad_request)
}

/// The error of a Jira read as the owner's page reads it: a code per state and the words. A 401 of Jira is a 502 here, so the page never
/// takes it for a refusal of its own token.
pub fn jira_error(e: JiraError) -> HttpError {
    let (status, code) = match &e {
        JiraError::NotConfigured => (StatusCode::CONFLICT, "jira_not_configured"),
        JiraError::Invalid(_) => (StatusCode::BAD_REQUEST, "invalid_input"),
        JiraError::NotFound => (StatusCode::NOT_FOUND, "jira_not_found"),
        JiraError::RateLimited { .. } => (StatusCode::TOO_MANY_REQUESTS, "jira_rate_limited"),
        JiraError::Refused => (StatusCode::BAD_GATEWAY, "jira_refused"),
        JiraError::Forbidden => (StatusCode::BAD_GATEWAY, "jira_forbidden"),
        _ => (StatusCode::BAD_GATEWAY, "jira_unavailable"),
    };
    HttpError(status, code, e.to_string())
}

/// `GET /api/time/jira`: the backend in use, the address, whether a credential is stored. Never the credential.
pub async fn get_jira(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.tracker.jira().view(&st.tracker.config().jira).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialBody {
    pub token: String,
}

/// `PUT /api/time/jira/credential {token}`: the owner's, for the address now set. Not on the agent's routes.
pub async fn put_credential(State(st): State<Arc<AppState>>, Json(body): Json<CredentialBody>) -> ApiResult<Json<Value>> {
    let hub = st.tracker.jira();
    hub.set_credential(&st.tracker.config().jira, &body.token).await.map_err(bad_request)?;
    Ok(Json(hub.view(&st.tracker.config().jira).await))
}

/// `DELETE /api/time/jira/credential`.
pub async fn delete_credential(State(st): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let hub = st.tracker.jira();
    hub.clear_credential().await.map_err(bad_request)?;
    Ok(Json(hub.view(&st.tracker.config().jira).await))
}

/// `POST /api/time/jira/test`: who am I, and nothing else.
pub async fn test(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.tracker.jira().test(&st.tracker.config().jira).await)
}

/// `GET /api/time/jira/issue?key=`.
pub async fn issue(State(st): State<Arc<AppState>>, Query(q): Query<DateQuery>) -> ApiResult<Json<Value>> {
    let reader = st.tracker.jira().reader(&st.tracker.config().jira).await.map_err(jira_error)?;
    let issue = reader.issue(q.key.as_deref().unwrap_or("")).await.map_err(jira_error)?;
    Ok(Json(json!(issue)))
}

/// `GET /api/time/jira/search?q=&limit=`: the owner's issues, for the picker.
pub async fn search(State(st): State<Arc<AppState>>, Query(q): Query<DateQuery>) -> ApiResult<Json<Value>> {
    let reader = st.tracker.jira().reader(&st.tracker.config().jira).await.map_err(jira_error)?;
    let found = reader.search_mine(q.q.as_deref().unwrap_or(""), q.limit.unwrap_or(20)).await.map_err(jira_error)?;
    Ok(Json(json!({"issues": found})))
}

/// `GET /api/time/jira/worklogs?date=` or `?month=YYYY-MM`: what Jira has, the owner's own.
pub async fn worklogs(State(st): State<Arc<AppState>>, Query(q): Query<DateQuery>) -> ApiResult<Json<Value>> {
    let reader = st.tracker.jira().reader(&st.tracker.config().jira).await.map_err(jira_error)?;
    if let Some(month) = &q.month {
        let first = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").map_err(|_| bad_request("month: YYYY-MM"))?;
        let list = reader.worklogs_month(chrono::Datelike::year(&first), chrono::Datelike::month(&first)).await.map_err(jira_error)?;
        return Ok(Json(json!({"month": month, "backend": reader.name(), "worklogs": list})));
    }
    let (text, ..) = crate::tracker::day_bounds(q.date.as_deref()).map_err(bad_request)?;
    let date = NaiveDate::parse_from_str(&text, "%Y-%m-%d").map_err(|_| bad_request("date: YYYY-MM-DD"))?;
    let list = reader.worklogs_day(date).await.map_err(jira_error)?;
    Ok(Json(json!({"date": text, "backend": reader.name(), "worklogs": list})))
}
