//! The door of `/api/agent/*` (agent-integration.md section 2): an agent token and nothing else (the owner's token is not accepted
//! here either), the limits of the token, and the note of the request.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::tokens::TokenView;
use super::wrap::AgentError;
use super::AgentApi;

/// The token behind a request that passed the door.
#[derive(Debug, Clone)]
pub struct Caller(pub TokenView);

pub async fn agent_door(State(api): State<Arc<AgentApi>>, mut req: Request, next: Next) -> Response {
    let presented = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::to_string);
    let Some(token) = presented.and_then(|t| api.tokens.authenticate(&t, SystemTime::now())) else {
        return AgentError::unauthorized().into_response();
    };
    if let Err(secs) = api.limits.request(&token.id, Instant::now()) {
        let res = AgentError::rate_limited(secs, &format!("{} requests a minute", api.limits.per_minute));
        api.note(&token, req.uri().path(), 429);
        return res;
    }
    let route = req.uri().path().to_string();
    req.extensions_mut().insert(Caller(token.clone()));
    let res = next.run(req).await;
    api.note(&token, &route, res.status().as_u16());
    res
}
