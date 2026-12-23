//! The routes of a migration (local-models.md section 13D, api.md section 9.1). They sit only on the owner-token router (`server.rs`);
//! no agent route, MCP route, tool or setting reaches them.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::server::ApiResult;
use crate::AppState;

#[derive(Deserialize, Default)]
pub struct PreviewQuery {
    /// The folder the owner typed; empty: the usual places.
    #[serde(default)]
    folder: Option<String>,
}

/// `GET /api/local-models/migrate?folder=`: the dry run; it reads only.
pub async fn preview(State(st): State<Arc<AppState>>, Query(q): Query<PreviewQuery>) -> ApiResult<Response> {
    let p = st.local_models.migrate_preview(q.folder.as_deref()).await;
    Ok((StatusCode::OK, Json(p)).into_response())
}
