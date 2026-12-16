//! The route of the self queue's card (factory.md section 10.9, api.md section 12): the owner's token only. The settings are written with
//! `PUT /api/settings` like every section.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::server::ApiResult;
use crate::tasks::store::SELF_QUEUE;
use crate::AppState;

/// `GET /api/self-queue`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let next = st.tasks.builtin(SELF_QUEUE).filter(|t| t.enabled).and_then(|t| t.next_run);
    Ok(Json(super::plan::view(&st.self_queue, next)).into_response())
}
