//! `GET /api/code-graph` (mcp-client.md section 10.7): the card of Settings -> MCP servers. The owner's page only; the switch and the
//! folder are saved with `PUT /api/settings` (the key is protected from the `settings` tool).

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::server::ApiResult;
use crate::AppState;

pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.code_graph.view()).into_response())
}
