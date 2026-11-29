//! The routes of `routes.md` section 8: the routes with their states, and the record of a turn's walk.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::server::ApiResult;
use crate::AppState;

/// `GET /api/routes`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.routes.view()).into_response())
}

#[derive(Deserialize)]
pub struct LogQuery {
    session: Option<String>,
    turn: Option<String>,
}

/// `GET /api/routes/log?session=&turn=`.
pub async fn log(State(st): State<Arc<AppState>>, Query(q): Query<LogQuery>) -> ApiResult<Response> {
    Ok(Json(serde_json::json!({"records": st.routes.log(q.session.as_deref(), q.turn.as_deref())})).into_response())
}
