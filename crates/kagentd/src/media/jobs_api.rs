//! The owner's routes of media jobs (api.md section 19.1, media.md section 9.2): list, one job, Cancel and Retry. An agent token gets 403
//! on them as on every owner route. The work is in functions over `Media`, tested without a server; the handlers wrap them. No answer
//! holds a key, a remote id or a ledger id.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::jobs::view;
use super::Media;
use crate::server::{not_found, ApiResult, HttpError};
use crate::AppState;

fn gone(id: &str) -> HttpError {
    not_found(format!("no media job {id}"))
}

/// `{jobs}` of a conversation, or all, newest first.
pub fn list(media: &Media, session: Option<&str>) -> Value {
    json!({"jobs": media.usage.counters.jobs(session).iter().map(view).collect::<Vec<_>>()})
}

pub fn one(media: &Media, id: &str) -> ApiResult<Value> {
    media.usage.counters.job(id).map(|r| view(&r)).ok_or_else(|| gone(id))
}

pub async fn cancel(media: &Arc<Media>, id: &str) -> ApiResult<Value> {
    match media.cancel_job(id).await {
        Ok(row) => Ok(view(&row)),
        Err(None) => Err(gone(id)),
        Err(Some(state)) => Err(HttpError(StatusCode::CONFLICT, "conflict", format!("the job already ended ({state})"))),
    }
}

pub fn retry(media: &Media, id: &str) -> ApiResult<Value> {
    match media.retry_job(id) {
        Ok(row) => Ok(view(&row)),
        Err(None) => Err(gone(id)),
        Err(Some(state)) => Err(HttpError(StatusCode::CONFLICT, "conflict", format!("only a job that was paid and not stored can be retried; this one is {state}"))),
    }
}

/// GET `/api/media/jobs?session=<id>`.
pub async fn get_jobs(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(list(&st.media, q.get("session").map(String::as_str).filter(|s| !s.is_empty()))).into_response())
}

/// GET `/api/media/jobs/:id`.
pub async fn get_job(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(one(&st.media, &id)?).into_response())
}

/// POST `/api/media/jobs/:id/cancel`.
pub async fn post_cancel(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(cancel(&st.media, &id).await?).into_response())
}

/// POST `/api/media/jobs/:id/retry`.
pub async fn post_retry(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(retry(&st.media, &id)?).into_response())
}
