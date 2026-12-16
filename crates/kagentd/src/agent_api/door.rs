//! The door of `/api/agent/*` (agent-integration.md section 2): an agent token and nothing else (the owner's token is not accepted
//! here either), the limits of the token, the flood lock (section 3.2), and the note of the request.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::flood::{Verdict, WRONG, WRONG_NAME};
use super::tokens::TokenView;
use super::wrap::AgentError;
use super::AgentApi;

/// The token behind a request that passed the door.
#[derive(Debug, Clone)]
pub struct Caller(pub TokenView);

pub async fn agent_door(State(api): State<Arc<AgentApi>>, mut req: Request, next: Next) -> Response {
    let presented = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::to_string);
    let Some(token) = presented.and_then(|t| api.tokens.authenticate(&t, SystemTime::now())) else {
        return wrong_token(&api).await;
    };
    // A token that floods is slowed, then locked (agent-integration.md section 3.2): a locked one runs nothing and is not noted one by one.
    match api.flood.verdict(&token.id, Instant::now()) {
        Verdict::Locked(secs) => return AgentError::locked(secs),
        Verdict::Slow(wait) => tokio::time::sleep(wait).await,
        Verdict::Go => {}
    }
    if let Err(secs) = api.limits.request(&token.id, Instant::now()) {
        let res = AgentError::rate_limited(secs, &format!("{} requests a minute", api.limits.per_minute));
        api.note(&token, req.uri().path(), 429);
        strike(&api, &token.id, &token.name);
        return res;
    }
    let route = req.uri().path().to_string();
    req.extensions_mut().insert(Caller(token.clone()));
    let res = next.run(req).await;
    api.note(&token, &route, res.status().as_u16());
    // Any other limit (output, calls at once, proposals) is a strike too.
    if res.status() == StatusCode::TOO_MANY_REQUESTS {
        strike(&api, &token.id, &token.name);
    }
    res
}

/// No bearer value, or one that is no token: the shared count of wrong tokens. While it is locked every wrong value is 429; a real
/// token is checked before this and still passes.
async fn wrong_token(api: &AgentApi) -> Response {
    match api.flood.verdict(WRONG, Instant::now()) {
        Verdict::Locked(secs) => return AgentError::locked(secs),
        Verdict::Slow(wait) => tokio::time::sleep(wait).await,
        Verdict::Go => {}
    }
    strike(api, WRONG, WRONG_NAME);
    AgentError::unauthorized().into_response()
}

fn strike(api: &AgentApi, key: &str, name: &str) {
    if let Some(lock) = api.flood.strike(key, name, Instant::now()) {
        api.locked(&lock);
    }
}
