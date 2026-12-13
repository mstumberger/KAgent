//! `POST /api/sessions/:id/fork` (fork.md, api.md section 6): a conversation forked at a message, or an edit of a message of the
//! owner. The copy is `kagent_core::session::fork`; this file holds the rules (nothing runs, no subagent or coder session), the
//! rename of the original for an edit, and the audit line. The work is in a function over the agent, tested without a server.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use kagent_core::agent::Agent;
use kagent_core::audit::AuditKind;
use kagent_core::protocol::AgentEvent;
use kagent_core::session::fork::ForkError;
use kagent_core::session::{SessionMeta, SessionOrigin};

use crate::project_api::{refuse_running, title_of, TITLE_CHARS};
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

const SHAPE: &str = "expected {messageIndex: a number, name: 1 to 120 characters, edit?: true or false}";
/// What the original is called after an edit.
const BEFORE_EDIT: &str = " (before edit)";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ForkBody {
    message_index: usize,
    name: String,
    #[serde(default)]
    edit: bool,
}

/// What the route answers: the new conversation and the original (renamed after an edit).
pub struct Forked {
    pub session: SessionMeta,
    pub original: SessionMeta,
}

fn conflict(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::CONFLICT, "conflict", msg.into())
}

fn internal(e: impl std::fmt::Display) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// The title of the original after an edit: the old one with the suffix, the old one cut so the whole stays within the limit.
pub fn before_edit(title: &str) -> String {
    let keep = TITLE_CHARS - BEFORE_EDIT.chars().count();
    let head: String = title.chars().take(keep).collect();
    format!("{}{BEFORE_EDIT}", head.trim_end())
}

/// A fork or an edit is not possible while the conversation (or a subagent of it) runs, or an approval of it waits.
async fn refuse_busy(agent: &Arc<Agent>, id: &str) -> Result<(), HttpError> {
    if refuse_running(agent, id).await.is_err() {
        return Err(conflict("the conversation is running: wait for the turn to end or stop it first"));
    }
    let family: Vec<String> = std::iter::once(id.to_string()).chain(agent.store().list().await.map_err(internal)?.into_iter().filter(|m| m.parent.as_deref() == Some(id)).map(|m| m.id)).collect();
    if agent.broker().pending().iter().any(|r| family.contains(&r.session_id)) {
        return Err(conflict("an approval of the conversation waits: answer it first"));
    }
    Ok(())
}

/// Fork session `id` as `body` asks; every check runs before anything is made.
pub async fn fork(agent: &Arc<Agent>, id: &str, body: &Value) -> Result<Forked, HttpError> {
    let given: ForkBody = serde_json::from_value(body.clone()).map_err(|_| bad_request(SHAPE))?;
    let name = title_of(&json!({"title": given.name})).map_err(bad_request)?;
    let src = agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    if matches!(src.origin, SessionOrigin::Subagent | SessionOrigin::Run) || src.coder.is_some() {
        return Err(conflict("the session of a subagent, a run or a coding agent cannot be forked: fork the conversation that started it"));
    }
    refuse_busy(agent, id).await?;
    let made = agent.store().fork(id, &name, given.message_index, given.edit).await.map_err(|e| match e {
        ForkError::Io(e) => internal(e),
        other => bad_request(other.to_string()),
    })?;
    let original = if given.edit {
        match agent.set_title(id, &before_edit(&src.title)).await {
            Ok(meta) => meta,
            Err(e) => {
                let _ = agent.store().delete(&made.id).await;
                return Err(internal(format!("{e:#}")));
            }
        }
    } else {
        src
    };
    if let Some(audit) = agent.audit() {
        let data = json!({"action": "fork", "session": id, "messageIndex": given.message_index, "newId": made.id, "edit": given.edit});
        if let Err(e) = audit.append(AuditKind::Change, id, data) {
            tracing::warn!("the audit line of a fork could not be written: {e:#}");
        }
    }
    Ok(Forked { session: made, original })
}

pub async fn post_fork(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let forked = fork(&st.agent, &id, &body).await?;
    // The other windows list the new conversation.
    let _ = st.events.send(AgentEvent::SessionUpdated { session_id: forked.session.id.clone(), title: forked.session.title.clone() });
    Ok((StatusCode::CREATED, Json(json!({"session": forked.session, "original": forked.original}))).into_response())
}

#[cfg(test)]
mod tests;
