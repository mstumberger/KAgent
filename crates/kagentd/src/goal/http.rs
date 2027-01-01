//! The owner's routes of a conversation's goal (session-goal.md section 10). From a paired phone a goal can be paused and removed,
//! never set or resumed (`remote/class.rs`).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::Refusal;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

impl From<Refusal> for HttpError {
    fn from(e: Refusal) -> Self {
        match e {
            Refusal::NotFound => HttpError(StatusCode::NOT_FOUND, "not_found", "no such conversation or goal".into()),
            Refusal::Invalid(m) => bad_request(m.to_string()),
            Refusal::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m.into()),
            Refusal::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetBody {
    text: String,
    max_turns: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeBody {
    max_turns: Option<u32>,
}

fn body<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, HttpError> {
    serde_json::from_value(value).map_err(|e| bad_request(format!("the goal cannot be read: {e}")))
}

/// `PUT /api/sessions/{id}/goal`.
pub async fn put(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(value): Json<Value>) -> ApiResult<Response> {
    let asked: SetBody = body(value)?;
    let goal = st.goals.set(&id, &asked.text, asked.max_turns).await?;
    Ok((StatusCode::OK, Json(json!({ "goal": goal }))).into_response())
}

/// `POST /api/sessions/{id}/goal/pause`.
pub async fn pause(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let goal = st.goals.pause_by_owner(&id).await?;
    Ok((StatusCode::OK, Json(json!({ "goal": goal }))).into_response())
}

/// `POST /api/sessions/{id}/goal/resume`; the body may be left out.
pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>, asked: Option<Json<Value>>) -> ApiResult<Response> {
    let asked: ResumeBody = match asked {
        Some(Json(value)) => body(value)?,
        None => ResumeBody::default(),
    };
    let goal = st.goals.resume(&id, asked.max_turns).await?;
    Ok((StatusCode::OK, Json(json!({ "goal": goal }))).into_response())
}

/// `DELETE /api/sessions/{id}/goal`.
pub async fn delete(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.goals.remove(&id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
