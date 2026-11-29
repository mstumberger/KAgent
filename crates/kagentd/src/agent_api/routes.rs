//! The routes an agent token reaches (agent-integration.md section 3), behind `door::agent_door`. `server.rs` mounts `routes()` beside the
//! nested API, so a path that is not one of these never sees an agent token.

use std::sync::Arc;

use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::json;

use super::door::{agent_door, Caller};
use super::AgentApi;

pub fn routes<S: Clone + Send + Sync + 'static>(api: Arc<AgentApi>) -> Router<S> {
    Router::new()
        .route("/api/agent/status", get(status))
        .layer(axum::middleware::from_fn_with_state(api.clone(), agent_door))
        .layer(Extension(api))
}

/// `GET /api/agent/status`.
async fn status(Extension(api): Extension<Arc<AgentApi>>, Extension(Caller(token)): Extension<Caller>) -> Response {
    super::wrap::ok(json!({"version": api.version, "token": {"id": token.id, "name": token.name}}))
}
