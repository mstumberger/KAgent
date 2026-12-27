//! The Gateway's own door, `/api/gateway/*` (remote.md section 6.3): the Gateway key and nothing else, without a device. Mounted beside the
//! nested API, so the owner's token never opens it.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::Router;

use super::door::presents_key;
use super::Remote;
use crate::server::{not_found, HttpError};

pub fn routes<S: Clone + Send + Sync + 'static>(remote: Arc<Remote>) -> Router<S> {
    Router::new()
        .route("/api/gateway/control", get(super::control::connect))
        .route("/api/gateway/{*rest}", any(no_route))
        .layer(middleware::from_fn_with_state(remote.clone(), gateway_door))
        .with_state(remote)
}

async fn no_route() -> HttpError {
    not_found("no such route")
}

async fn gateway_door(State(remote): State<Arc<Remote>>, req: Request, next: Next) -> Response {
    match remote.authenticate_gateway(req.headers()) {
        Ok(()) => next.run(req).await,
        Err(refusal) => {
            // Another credential is refused as everywhere; only a Gateway key that is refused is news.
            if presents_key(req.headers()) {
                remote.note_refusal(&refusal, "/api/gateway");
            }
            refusal.error().into_response()
        }
    }
}
