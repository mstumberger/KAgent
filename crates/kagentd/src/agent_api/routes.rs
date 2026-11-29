//! The routes an agent token reaches (agent-integration.md section 3), behind `door::agent_door`. `server.rs` mounts `routes()` beside the
//! nested API, so a path that is not one of these never sees an agent token.

use std::sync::Arc;

use axum::routing::{get, post};
use axum::{Extension, Router};

use super::door::agent_door;
use super::{read, write, AgentApi};

pub fn routes<S: Clone + Send + Sync + 'static>(api: Arc<AgentApi>) -> Router<S> {
    Router::new()
        .route("/api/agent/status", get(read::status))
        .route("/api/agent/diagnose", get(read::diagnose))
        .route("/api/agent/tools", get(read::tools))
        .route("/api/agent/call", post(read::call))
        .route("/api/agent/changes", get(read::changes))
        .route("/api/agent/propose", post(write::propose))
        .route("/api/agent/proposals/{id}", get(write::get_proposal))
        .route("/api/agent/apply", post(write::apply))
        .route("/api/agent/undo", post(write::undo))
        .layer(axum::middleware::from_fn_with_state(api.clone(), agent_door))
        .layer(Extension(api))
}
