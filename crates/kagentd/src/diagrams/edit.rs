//! `POST /api/sessions/:id/diagrams/:diagramId/edit` (diagrams.md section 13.6): the owner's edited flow becomes a message of the
//! conversation. The page sends the edited diagram and nothing else: the original is the stored one, the difference and every word of the
//! message are the daemon's.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::{Agent, SendOutcome, TurnOpts};
use kagent_core::diagram::{self, Body, Diagram};
use kagent_core::protocol::{DiagramEdit, Message, Role, Via};
use kagent_core::session::SessionOrigin;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{marker, Diagrams};
use crate::panels::plain_id;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

const SHAPE: &str = "expected {diagram}: the edited diagram and nothing else";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditBody {
    diagram: Value,
}

fn internal(e: impl std::fmt::Display) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// `<session>.<n>`: the two parts of the marker.
fn parts(id: &str) -> Option<(&str, usize)> {
    let (session, n) = id.rsplit_once('.')?;
    let plain = plain_id(session) && !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| n.parse().ok()).flatten().map(|n| (session, n))
}

/// Whether the conversation made the diagram: a successful `diagram_show` result that starts with its marker.
fn made_it(messages: &[Message], session: &str, n: usize) -> bool {
    let line = marker(session, n);
    messages.iter().any(|m| m.role == Role::Tool && !m.is_error && m.tool_name.as_deref() == Some("diagram_show") && m.content.lines().next() == Some(line.as_str()))
}

/// The stored diagram, checked again as a call of the tool would be.
async fn stored(diagrams: &Diagrams, session: &str, n: usize) -> Result<Diagram, HttpError> {
    let mut value: Value = serde_json::from_slice(&diagrams.bytes(session, n).await?).map_err(|_| not_found("the stored diagram cannot be read"))?;
    if let Some(obj) = value.as_object_mut() {
        obj.remove("version");
    }
    diagram::check(&value).map_err(|_| not_found("the stored diagram cannot be read"))
}

/// Every check, then the message. Nothing is posted when one of them fails.
pub async fn edit(agent: &Arc<Agent>, diagrams: &Diagrams, session: &str, id: &str, body: &Value) -> Result<SendOutcome, HttpError> {
    // An object only: serde would read a list as the fields in order.
    let given: EditBody = body.is_object().then(|| serde_json::from_value(body.clone()).ok()).flatten().ok_or_else(|| bad_request(SHAPE))?;
    let (source, n) = parts(id).ok_or_else(|| bad_request("the diagram id is <session>.<number>"))?;
    let meta = agent.store().meta(session).await.map_err(|_| not_found(format!("session {session} not found")))?;
    if meta.origin == SessionOrigin::Subagent {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", "the session of a subagent is read-only: talk to the session that started it".into()));
    }
    // Before anything else: a turn that cannot start would store nothing and the owner's edit would be gone.
    if let Some(why) = agent.turn_refusal(session).await.map_err(internal)? {
        return Err(HttpError(StatusCode::CONFLICT, "refused", format!("not sent: {why}")));
    }
    if !made_it(&agent.messages(session).await.map_err(internal)?, source, n) {
        return Err(not_found("this conversation has no such diagram"));
    }
    let original = stored(diagrams, source, n).await?;
    let Body::Flow { nodes, edges } = &original.body else { return Err(bad_request("only a flow diagram can be edited")) };
    let edited = diagram::check(&given.diagram).map_err(bad_request)?;
    let Body::Flow { nodes: new_nodes, edges: new_edges } = &edited.body else { return Err(bad_request("only a flow diagram can be edited")) };
    let changes = diagram::diff((nodes, edges), (new_nodes, new_edges));
    if changes.is_empty() {
        return Err(bad_request("nothing changed: this is the diagram as it was drawn"));
    }
    // Only the boxes and wires are taken from the page: the title, the evidence and the source stay the original's.
    let result = Diagram { body: edited.body.clone(), ..original };
    let text = crate::prompt::diagram_edit::message(&result, &changes, meta.project.as_deref());
    let diagram = serde_json::to_value(&result).map_err(internal)?;
    let edit = DiagramEdit { of: format!("{source}/{n}"), changes, diagram };
    // Not `by_owner`: the text carries words of a drawing (section 13.7).
    let opts = TurnOpts { diagram_edit: Some(Box::new(edit)), ..Default::default() };
    agent.send_with(session, text, Via::Text, opts).await.map_err(internal)
}

pub async fn post_edit(State(st): State<Arc<AppState>>, Path((id, diagram)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let said = match edit(&st.agent, &st.diagrams, &id, &diagram, &body).await? {
        SendOutcome::Started { turn_id, .. } => json!({"status": "started", "turnId": turn_id}),
        SendOutcome::Queued => json!({"status": "queued"}),
    };
    Ok(Json(said).into_response())
}

#[cfg(test)]
mod tests;
