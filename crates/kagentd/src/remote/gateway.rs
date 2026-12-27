//! The Gateway's own door, `/api/gateway/*` (remote.md section 6.3): the Gateway key and nothing else, without a device. Mounted beside the
//! nested API, so the owner's token never opens it.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::HeaderMap;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use kagent_core::remote::pair::{Paired, MOST_REQUEST, SOURCE_HEADER};

use super::door::presents_key;
use super::Remote;
use crate::server::{not_found, ApiResult, HttpError};

pub fn routes<S: Clone + Send + Sync + 'static>(remote: Arc<Remote>) -> Router<S> {
    Router::new()
        .route("/api/gateway/control", get(super::control::connect))
        .route("/api/gateway/pair", post(pair).layer(DefaultBodyLimit::max(MOST_REQUEST)))
        .route("/api/gateway/{*rest}", any(no_route))
        // `route_layer`, not `layer`: that one is around the fallback too, and a merge could make it the answer to every unknown path.
        .route_layer(middleware::from_fn_with_state(remote.clone(), gateway_door))
        .with_state(remote)
}

async fn no_route() -> HttpError {
    not_found("no such route")
}

/// A phone's request, passed on by the Gateway (section 7.3).
async fn pair(State(remote): State<Arc<Remote>>, headers: HeaderMap, body: Bytes) -> ApiResult<Json<Paired>> {
    // Only for the audit log. The Gateway's word, as the device of a request is.
    let source = headers.get(SOURCE_HEADER).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    remote.pair(&body, source).map(Json)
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
