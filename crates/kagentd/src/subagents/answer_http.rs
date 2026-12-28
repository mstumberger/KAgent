//! The routes of the answer fact (agents.md section 12.8): the stored one, and the last answer read again against a profile's
//! contract of today. Neither can reach a model: the check is a pure function of the stored text.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use kagent_core::agent::children::AnswerFact;
use kagent_core::agent::Agent;
use serde::Deserialize;

use crate::subagents::http::Refusal;
use crate::subagents::ProfileHub;
use crate::server::ApiResult;
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractBody {
    profile: String,
}

fn no_session(id: &str) -> Refusal {
    Refusal(StatusCode::NOT_FOUND, "not_found", format!("no session '{id}'"))
}

/// The stored fact of a session; `None` when it has none.
pub async fn stored(agent: &Agent, id: &str) -> Result<Option<AnswerFact>, Refusal> {
    agent.store().meta(id).await.map_err(|_| no_session(id))?;
    Ok(agent.answer_fact(id).await)
}

/// The last answer of the session against `profile`'s contract, not stored.
pub async fn read_again(agent: &Agent, profiles: &ProfileHub, id: &str, profile: &str) -> Result<AnswerFact, Refusal> {
    agent.store().meta(id).await.map_err(|_| no_session(id))?;
    profiles.reload();
    let found = profiles.find(profile).ok_or_else(|| Refusal(StatusCode::NOT_FOUND, "not_found", format!("no profile '{profile}'")))?;
    let contract = found.output.ok_or_else(|| Refusal(StatusCode::BAD_REQUEST, "invalid_input", format!("the profile '{profile}' has no answer shape (output)")))?;
    agent.read_answer_again(id, profile, &contract).await.map_err(|e| Refusal(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the session cannot be read: {e}")))
}

/// GET `/api/sessions/:id/answer`.
pub async fn get(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Json<Option<AnswerFact>>> {
    Ok(Json(stored(&st.agent, &id).await?))
}

/// POST `/api/sessions/:id/answer/extract`.
pub async fn extract(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<ExtractBody>) -> ApiResult<Json<AnswerFact>> {
    Ok(Json(read_again(&st.agent, &st.subagents.profiles, &id, &body.profile).await?))
}

#[cfg(test)]
mod tests;
