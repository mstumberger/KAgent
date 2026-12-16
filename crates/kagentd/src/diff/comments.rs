//! The owner's line comments on the diff of a journal change and of a ticket (diff.md section 10), as section 9 does for a task's
//! diff: the note holds the owner's words and the path and line only, never a line of the diff. A journal change's comments go to
//! the conversation that made the change, a ticket's become one note of the ticket. Both routes are the owner's: not under
//! `/api/agent/*`, and no tool and no MCP tool reaches them.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::{Agent, SendOutcome, TurnOpts};
use kagent_core::journal::ChangeJournal;
use kagent_core::protocol::Via;
use kagent_core::session::SessionOrigin;
use serde_json::{json, Value};

use crate::runs::comments::note_with;
use crate::server::{not_found, ApiResult, HttpError};
use crate::tickets::{By, Tickets, Update};
use crate::AppState;

const CHANGE_HEADER: &str = "Review comments from the owner on one of your changes (the owner's own words, by file and line):";
const TICKET_HEADER: &str = "Review comments from the owner on the changes of this ticket (the owner's own words, by file and line):";

/// The note for a change: `(session of the change, the note, the number of comments)`. 400 for a bad body, 404 for an unknown change.
pub fn change_note(journal: &ChangeJournal, id: &str, body: &Value) -> Result<(String, String, usize), HttpError> {
    let (note, n) = note_with(body, CHANGE_HEADER)?;
    let change = journal.get(id).map_err(|_| not_found(format!("no change {id}")))?;
    Ok((change.session_id, note, n))
}

/// Send the comments on a journal change to the conversation that made it: as the owner's message there (it starts the turn, or waits
/// behind the one that runs, as a message he types does). A subagent's session is read-only: a running one is told, an ended one refuses.
pub async fn send_change(agent: &Arc<Agent>, journal: &ChangeJournal, id: &str, body: &Value) -> Result<Value, HttpError> {
    let (session, note, n) = change_note(journal, id, body)?;
    let meta = agent.store().meta(&session).await.map_err(|_| not_found("the conversation that made this change no longer exists"))?;
    if meta.origin == SessionOrigin::Subagent {
        let receipt = crate::subagents::tell_http::tell(agent, &session, &json!({"text": note})).await?;
        return Ok(json!({"via": "steering", "id": receipt["id"], "state": receipt["state"], "comments": n}));
    }
    match agent.send_with(&session, note, Via::Text, TurnOpts::default()).await {
        Ok(SendOutcome::Started { .. }) => Ok(json!({"via": "conversation", "state": "started", "comments": n})),
        Ok(SendOutcome::Queued) => Ok(json!({"via": "conversation", "state": "queued", "comments": n})),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}"))),
    }
}

/// Send the comments on a ticket's diff: one note of the ticket, `by: owner`.
pub fn send_ticket(tickets: &Tickets, key: &str, body: &Value) -> Result<Value, HttpError> {
    let (note, n) = note_with(body, TICKET_HEADER)?;
    let (ticket, _) = tickets.update(key, Update { note: Some(note), ..Default::default() }, By::Owner)?;
    Ok(json!({"via": "ticket", "state": "noted", "comments": n, "notes": ticket.notes.len()}))
}

/// `POST /api/changes/:id/comments`.
pub async fn post_change(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::ACCEPTED, Json(send_change(&st.agent, &st.services.journal, &id, &body).await?)).into_response())
}

/// `POST /api/tickets/:key/comments`.
pub async fn post_ticket(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::ACCEPTED, Json(send_ticket(&st.tickets, &key, &body)?)).into_response())
}
