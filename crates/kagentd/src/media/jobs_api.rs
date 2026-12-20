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

use super::jobs::{view, RetryRefused};
use super::Media;
use crate::server::{not_found, ApiResult, HttpError};
use crate::AppState;

fn gone(id: &str) -> HttpError {
    not_found(format!("no media job {id} in this conversation"))
}

/// One job is asked for one conversation (`?session=`): a job of another conversation, or a request without it, is a 404 (review S7).
fn scoped(media: &Media, id: &str, session: Option<&str>) -> ApiResult<crate::usage::media_jobs::JobRow> {
    media.usage.counters.job(id).filter(|r| session.is_some_and(|s| s == r.session)).ok_or_else(|| gone(id))
}

/// `{jobs}` of a conversation, or all, newest first.
pub fn list(media: &Media, session: Option<&str>) -> Value {
    json!({"jobs": media.usage.counters.jobs(session).iter().map(view).collect::<Vec<_>>()})
}

pub fn one(media: &Media, id: &str, session: Option<&str>) -> ApiResult<Value> {
    scoped(media, id, session).map(|r| view(&r))
}

pub async fn cancel(media: &Arc<Media>, id: &str, session: Option<&str>) -> ApiResult<Value> {
    scoped(media, id, session)?;
    match media.cancel_job(id).await {
        Ok(row) => Ok(view(&row)),
        Err(None) => Err(gone(id)),
        Err(Some(state)) => Err(HttpError(StatusCode::CONFLICT, "conflict", format!("the job already ended ({state})"))),
    }
}

pub fn retry(media: &Media, id: &str, session: Option<&str>) -> ApiResult<Value> {
    scoped(media, id, session)?;
    match media.retry_job(id) {
        Ok(row) => Ok(view(&row)),
        Err(RetryRefused::Gone) => Err(gone(id)),
        Err(RetryRefused::State(state)) => Err(HttpError(StatusCode::CONFLICT, "conflict", format!("only a job that was paid and not stored can be retried; this one is {state}"))),
        Err(RetryRefused::Busy(n)) => Err(HttpError(StatusCode::CONFLICT, "busy", format!("KAgent has {n} media jobs running, the most there can be; retry when one ends"))),
        Err(RetryRefused::Conversation(n)) => Err(HttpError(StatusCode::CONFLICT, "busy", format!("this conversation has {n} media jobs running, the most there can be; retry when one ends"))),
    }
}

/// GET `/api/media/jobs?session=<id>`.
pub async fn get_jobs(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(list(&st.media, q.get("session").map(String::as_str).filter(|s| !s.is_empty()))).into_response())
}

fn session_of(q: &HashMap<String, String>) -> Option<&str> {
    q.get("session").map(String::as_str).filter(|s| !s.is_empty())
}

/// GET `/api/media/jobs/:id?session=<id>`.
pub async fn get_job(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(one(&st.media, &id, session_of(&q))?).into_response())
}

/// POST `/api/media/jobs/:id/cancel?session=<id>`.
pub async fn post_cancel(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(cancel(&st.media, &id, session_of(&q)).await?).into_response())
}

/// POST `/api/media/jobs/:id/retry?session=<id>`.
pub async fn post_retry(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(retry(&st.media, &id, session_of(&q))?).into_response())
}
