//! The routes of the session review (factory.md sections 9.5 to 9.8, api.md section 12): the owner's token only (an agent token is 403 at
//! the door, like every route of the owner). The work is in `Review`; the handlers wrap it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::findings::Finding;
use super::store::Report;
use super::{Review, ReviewError};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

impl From<ReviewError> for HttpError {
    fn from(e: ReviewError) -> Self {
        match e {
            ReviewError::Invalid(m) => HttpError(StatusCode::BAD_REQUEST, "invalid_input", m),
            ReviewError::NotReady(m) => HttpError(StatusCode::BAD_REQUEST, "not_ready", m),
            ReviewError::NotFound(m) => HttpError(StatusCode::NOT_FOUND, "not_found", m),
            ReviewError::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
            ReviewError::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
        }
    }
}

/// What the page reads.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub enabled: bool,
    pub sessions_per_day: u32,
    /// Sessions sent to Claude Code today.
    pub today: u32,
    pub running: bool,
    pub last: Option<Report>,
    pub findings: Vec<Finding>,
}

impl Review {
    pub fn view(&self) -> View {
        let cfg = self.config();
        let mut findings = self.files.findings();
        findings.reverse();
        View { enabled: cfg.enabled, sessions_per_day: cfg.sessions_per_day, today: self.files.count(self.today()), running: self.is_running(), last: self.files.last(), findings }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartBody {
    #[serde(default)]
    sessions: Option<Vec<String>>,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinBody {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn shape(what: &str, e: serde_json::Error) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("{what}: {e}"))
}

/// `GET /api/review`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.review.view()).into_response())
}

/// `POST /api/review/start {sessions?, force?}`: at once; the review goes on in the daemon.
pub async fn post_start(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: StartBody = serde_json::from_value(body).map_err(|e| shape("expected {sessions?: [id], force?: bool}", e))?;
    if b.sessions.as_ref().is_some_and(|s| s.is_empty() || s.len() > 100) {
        return Err(HttpError(StatusCode::BAD_REQUEST, "invalid_input", "sessions: 1 to 100 ids".into()));
    }
    let n = st.review.start(b.sessions, b.force).await?;
    Ok(Json(json!({"started": true, "sessions": n})).into_response())
}

/// `POST /api/review/findings/:id/accept {}`.
pub async fn post_accept(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let _: Empty = serde_json::from_value(body).map_err(|e| shape("expected {}", e))?;
    Ok(Json(st.review.accept(&id)?).into_response())
}

/// `POST /api/review/findings/:id/drop {}`.
pub async fn post_drop(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let _: Empty = serde_json::from_value(body).map_err(|e| shape("expected {}", e))?;
    Ok(Json(st.review.drop_finding(&id)?).into_response())
}

/// `POST /api/review/findings/:id/join {key}`.
pub async fn post_join(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: JoinBody = serde_json::from_value(body).map_err(|e| shape("expected {key}", e))?;
    Ok(Json(st.review.join(&id, &b.key)?).into_response())
}
