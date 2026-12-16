//! The owner's side of the tokens (agent-integration.md section 2): Settings -> Agents makes, lists, changes and revokes them.
//! Bearer token of the owner, like the rest of the API; a token comes back in the answer of its create only.

use std::sync::Arc;
use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::tokens::{TokenAllow, TokenError};
use super::AgentApi;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

/// `GET /api/agent-tokens`: the tokens, the defaults of `agents.allow`, the recent requests and the proposals that wait.
pub fn view(api: &AgentApi) -> Value {
    let section = api.settings.read().unwrap().agents_config();
    json!({
        "tokens": api.tokens.list(),
        "defaults": super::allow::defaults(&api.settings.read().unwrap()),
        "configured": section.allow,
        "eligible": super::allow::ELIGIBLE,
        "recent": api.recent(),
        "proposals": api.proposals.view(),
        "locks": api.flood.locks(std::time::Instant::now()),
        "limits": {"requestsPerMinute": api.limits.per_minute, "concurrentCalls": api.limits.concurrent, "answerBytes": super::limits::ANSWER_BYTES, "bytesPerMinute": api.limits.bytes_per_minute},
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateIn {
    name: String,
    #[serde(default)]
    expires_in_days: Option<u32>,
    #[serde(default)]
    allow: TokenAllow,
}

fn failure(e: TokenError) -> HttpError {
    match e {
        TokenError::BadName(m) => bad_request(m),
        TokenError::BadExpiry => bad_request("the expiry is 1 to 365 days"),
        TokenError::Taken => HttpError(StatusCode::CONFLICT, "conflict", "a token of that name exists".into()),
        TokenError::Full => HttpError(StatusCode::CONFLICT, "conflict", format!("{} tokens exist: revoke one first", super::tokens::MAX_TOKENS)),
        TokenError::Failed(e) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e),
    }
}

pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(view(&st.agent_api)).into_response())
}

/// `POST /api/agent-tokens {name, expiresInDays?, allow?}` -> 201 `{token, id, name, ...}`: the only answer that holds a token.
pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::CREATED, Json(create(&st.agent_api, body)?)).into_response())
}

/// `PUT /api/agent-tokens/:id {allow}`.
pub async fn put(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(change(&st.agent_api, &id, body)?).into_response())
}

/// `DELETE /api/agent-tokens/:id`: the next request of the token is 401.
pub async fn delete(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    revoke(&st.agent_api, &id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/agent-tokens/:id/unlock` (`wrong` for the count of wrong tokens): the lock after a flood is lifted (agent-integration.md
/// section 3.2); 404 when nothing is locked.
pub async fn unlock(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(unlock_count(&st.agent_api, &id)?).into_response())
}

pub fn unlock_count(api: &AgentApi, id: &str) -> Result<Value, HttpError> {
    if !api.flood.unlock(id, std::time::Instant::now()) {
        return Err(not_found(format!("{id} is not locked")));
    }
    tracing::info!(token = %id, "agent door: the owner unlocked a count");
    api.changed();
    Ok(json!({"ok": true}))
}

pub fn create(api: &AgentApi, body: Value) -> Result<Value, HttpError> {
    let input: CreateIn = serde_json::from_value(body).map_err(|e| bad_request(format!("a token is {{name, expiresInDays?, allow?}}: {e}")))?;
    let (token, view) = api.tokens.create(&input.name, input.expires_in_days, super::allow::clean(input.allow), SystemTime::now()).map_err(failure)?;
    api.changed();
    let mut out = serde_json::to_value(&view).unwrap_or(Value::Null);
    out["token"] = json!(token);
    Ok(out)
}

pub fn change(api: &AgentApi, id: &str, body: Value) -> Result<Value, HttpError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct In {
        allow: TokenAllow,
    }
    let input: In = serde_json::from_value(body).map_err(|e| bad_request(format!("a change is {{allow: {{read?, propose?}}}}: {e}")))?;
    match api.tokens.set_allow(id, super::allow::clean(input.allow)) {
        Ok(true) => {
            api.changed();
            Ok(json!(api.tokens.get(id)))
        }
        Ok(false) => Err(not_found(format!("no agent token {id}"))),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e)),
    }
}

pub fn revoke(api: &AgentApi, id: &str) -> Result<(), HttpError> {
    match api.tokens.revoke(id) {
        Ok(true) => {
            api.proposals.cancel_token(id);
            api.flood.forget(id);
            api.changed();
            Ok(())
        }
        Ok(false) => Err(not_found(format!("no agent token {id}"))),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e)),
    }
}
