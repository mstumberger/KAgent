//! The routes of the desk (factory.md sections 5.4 to 5.7, api.md section 12): the owner's token only (an agent token is 403 at the
//! door, like every route of the owner). The work is in `Desk`; the handlers wrap it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::Value;

use super::go::Caller;
use super::{Desk, DeskError, Trigger};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

impl From<DeskError> for HttpError {
    fn from(e: DeskError) -> Self {
        match e {
            DeskError::Invalid(m) => HttpError(StatusCode::BAD_REQUEST, "invalid_input", m),
            DeskError::NotFound(m) => HttpError(StatusCode::NOT_FOUND, "not_found", m),
            DeskError::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
            DeskError::Stale(m) => HttpError(StatusCode::CONFLICT, "stale", m),
            DeskError::Forbidden(m) => HttpError(StatusCode::FORBIDDEN, "forbidden", m),
            DeskError::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
        }
    }
}

/// The Plan button: a plan now, whatever `desk.autoPlan` says (the other checks hold).
pub async fn plan(desk: &Arc<Desk>, key: &str) -> Result<super::View, DeskError> {
    desk.start(key, Trigger::Click, None).await?;
    desk.view(key)
}

/// `GET /api/tickets/:key/desk`.
pub async fn get(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> ApiResult<Response> {
    Ok(Json(st.desk.view(&key)?).into_response())
}

/// `POST /api/tickets/:key/desk/plan`.
pub async fn post_plan(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> ApiResult<Response> {
    Ok(Json(plan(&st.desk, &key).await?).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GoBody {
    plan_hash: String,
    /// The owner's choice beside Go (factory.md section 7.1); absent: `desk.build`.
    #[serde(default)]
    build: Option<super::settings::Build>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangesBody {
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn shape(what: &str, e: serde_json::Error) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("{what}: {e}"))
}

/// `POST /api/tickets/:key/desk/go {planHash}`: the owner's click in the window. Only the owner's token reaches this handler (the door).
pub async fn post_go(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: GoBody = serde_json::from_value(body).map_err(|e| shape("expected {planHash, build?: single | team}", e))?;
    Ok(Json(st.desk.go_with(&key, &b.plan_hash, Caller::OwnerWindow, b.build).await?).into_response())
}

/// `POST /api/tickets/:key/desk/changes {text}`.
pub async fn post_changes(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: ChangesBody = serde_json::from_value(body).map_err(|e| shape("expected {text}", e))?;
    Ok(Json(st.desk.changes(&key, &b.text).await?).into_response())
}

/// `POST /api/tickets/:key/desk/drop {}`.
pub async fn post_drop(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let _: Empty = serde_json::from_value(body).map_err(|e| shape("expected {}", e))?;
    Ok(Json(st.desk.drop_ticket(&key).await?).into_response())
}

/// `POST /api/tickets/:key/desk/start {}`: the owner looked at a ticket that waits and queues it as it is now (factory.md section 12.6).
pub async fn post_start(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let _: Empty = serde_json::from_value(body).map_err(|e| shape("expected {}", e))?;
    st.desk.press_start(&key).await?;
    Ok(Json(st.desk.queue_view()).into_response())
}

/// `GET /api/desk/queue`.
pub async fn get_queue(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.desk.queue_view()).into_response())
}

/// `POST /api/desk/pause {}`.
pub async fn post_pause(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let _: Empty = serde_json::from_value(body).map_err(|e| shape("expected {}", e))?;
    st.desk.pause_queue(super::doors::PAUSED_BY_OWNER);
    Ok(Json(st.desk.queue_view()).into_response())
}

/// `POST /api/desk/resume {}`.
pub async fn post_resume(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let _: Empty = serde_json::from_value(body).map_err(|e| shape("expected {}", e))?;
    st.desk.resume_queue();
    Ok(Json(st.desk.queue_view()).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildBody {
    build: super::settings::Build,
}

/// `POST /api/tickets/:key/desk/build {build}`: who builds this ticket, the owner's choice kept on it (factory.md section 10.6).
pub async fn post_build(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: BuildBody = serde_json::from_value(body).map_err(|e| shape("expected {build: single | team}", e))?;
    Ok(Json(st.desk.set_build(&key, b.build).await?).into_response())
}
