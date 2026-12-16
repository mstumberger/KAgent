//! The routes an agent token reaches (agent-integration.md section 3), behind `door::agent_door`. `server.rs` mounts `routes()` beside the
//! nested API, so a path that is not one of these never sees an agent token.

use std::sync::Arc;

use axum::routing::{get, post};
use axum::{Extension, Router};

use super::door::agent_door;
use super::{read, research, write, AgentApi};

pub fn routes<S: Clone + Send + Sync + 'static>(api: Arc<AgentApi>) -> Router<S> {
    // What changes something, or tells what changed: never for a research run's token (agent-integration.md section 2.1).
    let writes = Router::new()
        .route("/api/agent/changes", get(read::changes))
        .route("/api/agent/propose", post(write::propose))
        .route("/api/agent/proposals/{id}", get(write::get_proposal))
        .route("/api/agent/apply", post(write::apply))
        .route("/api/agent/undo", post(write::undo))
        .route_layer(axum::middleware::from_fn(research::refuse_run_tokens));
    Router::new()
        .route("/api/agent/status", get(read::status))
        .route("/api/agent/diagnose", get(read::diagnose))
        .route("/api/agent/tools", get(read::tools))
        .route("/api/agent/call", post(read::call))
        .merge(writes)
        .layer(axum::middleware::from_fn_with_state(api.clone(), agent_door))
        .layer(Extension(api))
}
