//! The owner's routes of the mailbox watches (mail-watch.md section 10, api.md). Only the owner's token reaches them (`guard_api`); from
//! a paired phone the two reads and switching off pass and every other write needs a Step-up (`remote/`). No route returns a password.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::service::Form;
use super::store::Refusal;
use super::switch::asked;
use crate::runs::http::redacted;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

impl From<Refusal> for HttpError {
    fn from(e: Refusal) -> Self {
        match e {
            Refusal::Invalid(m) => bad_request(m),
            Refusal::NotFound(m) => HttpError(StatusCode::NOT_FOUND, "not_found", m),
            Refusal::Stale(m) => HttpError(StatusCode::CONFLICT, "revision_changed", m),
            Refusal::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
            Refusal::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
        }
    }
}

/// The body as the form; an unknown field fails, and the words are the parser's own about the owner's own request.
fn form(value: Value) -> Result<Form, HttpError> {
    serde_json::from_value(value).map_err(|e| bad_request(format!("the watch cannot be read: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordBody {
    password: String,
}

/// `GET /api/mail-watches`.
pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    redacted(&st, StatusCode::OK, st.mail_watches.list().await)
}

/// `POST /api/mail-watches`: a new watch, which is off.
pub async fn post(State(st): State<Arc<AppState>>, Json(value): Json<Value>) -> ApiResult<Response> {
    let made = st.mail_watches.create(form(value)?)?;
    Ok(redacted(&st, StatusCode::CREATED, st.mail_watches.view(&made).await))
}

/// `PUT /api/mail-watches/{id}`: the whole form.
pub async fn put(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(value): Json<Value>) -> ApiResult<Response> {
    let saved = st.mail_watches.update(&id, form(value)?).await?;
    Ok(redacted(&st, StatusCode::OK, st.mail_watches.view(&saved).await))
}

/// `PUT /api/mail-watches/{id}/enabled`: on or off and nothing else. Off passes from a phone, on needs a Step-up (`remote/class.rs`).
pub async fn put_enabled(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(value): Json<Value>) -> ApiResult<Response> {
    let watch = st.mail_watches.switch(&id, asked(&value)?).await?;
    Ok(redacted(&st, StatusCode::OK, st.mail_watches.view(&watch).await))
}

/// `DELETE /api/mail-watches/{id}`: the watch and its password.
/// `?leavePassword=true`: also when the password cannot be cleared (a keyring that is gone), which the refusal of a plain delete names.
pub async fn delete(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(query): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    st.mail_watches.delete(&id, query.get("leavePassword").is_some_and(|v| v == "true")).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `PUT /api/mail-watches/{id}/password {password}`: write only.
pub async fn put_password(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<PasswordBody>) -> ApiResult<Response> {
    st.mail_watches.set_password(&id, &body.password).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/mail-watches/{id}/check`.
pub async fn check(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let result = st.mail_watches.check(&id).await?;
    Ok(redacted(&st, StatusCode::OK, serde_json::to_value(result).unwrap_or_default()))
}

/// `GET /api/mail-watches/{id}/decisions`: the messages that were not read, oldest first.
pub async fn decisions(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let all = st.mail_watches.decisions(&id)?;
    Ok(redacted(&st, StatusCode::OK, json!({"decisions": all})))
}

/// `POST /api/mail-watches/{id}/receipts/{hash}/read`: Read now.
pub async fn read(State(st): State<Arc<AppState>>, Path((id, hash)): Path<(String, String)>) -> ApiResult<Response> {
    let r = st.mail_watches.read_now(&id, &hash).await?;
    Ok(redacted(&st, StatusCode::OK, json!({"hash": hash, "at": r.at, "state": r.state, "reason": r.reason, "session": r.session})))
}

/// `POST /api/mail-watches/{id}/mismatch/dismiss`.
pub async fn dismiss(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.mail_watches.dismiss(&id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
