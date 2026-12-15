//! The routes of the desk (factory.md sections 5.4 to 5.7, api.md section 12): the owner's token only (an agent token is 403 at the
//! door, like every route of the owner). The work is in `Desk`; the handlers wrap it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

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
