//! Out of the Inbox into a project (factory.md section 12.11, security work). A new ticket with a new key, the two linked by a note each, the
//! Inbox one closed. Only the owner in the window: there is no action of the `tickets` tool and no route for an agent token.
//! The origin goes with the text: a text that is not the owner's own never becomes a start by being moved.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use kagent_core::audit::remote::RemoteOrigin;
use serde::Deserialize;
use serde_json::{json, Value};

use super::desk::why::Shown;
use super::{invalid, store::project_name, By, Create, Kind, Mover, State as TState, Ticket, TicketError, Tickets, Update, MAX_NOTES};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

/// What only the daemon may hand to a new ticket, never read from a body.
#[derive(Debug, Default)]
pub struct Carried {
    pub note: Option<String>,
    /// The done-when lines were not written by the owner and stay so.
    pub done_when_by_agent: bool,
    pub from_phone: bool,
}

/// The body of `POST /api/tickets/:key/move`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveInput {
    pub project: String,
    pub kind: Kind,
    /// Given in the dialog, so the owner's; empty copies the ticket's lines.
    #[serde(default)]
    pub done_when: Vec<String>,
}

/// Who wrote the text when it was not the owner by his own hand: `Some` with the word of the history the new ticket is made by.
/// `copied`: the done-when lines of the ticket go along (the owner typed none in their place).
fn not_his(t: &Ticket, copied: bool) -> Option<By> {
    let model_made = !t.history.first().is_some_and(|e| e.what == "created" && e.by == By::Owner);
    let rewritten = t.history.iter().any(|e| e.by == By::Agent && (e.what == "title" || e.what == "description"));
    if model_made || rewritten {
        return Some(By::Agent);
    }
    let his_lines = !copied || t.done_when.is_empty() || t.done_when_is_owners();
    (t.outside_text || t.from_phone || !his_lines).then_some(By::Owner)
}

impl Tickets {
    /// Move an Inbox ticket into `input.project` (a folder already checked). The answer is the new ticket and the closed one.
    pub fn move_out(&self, key: &str, input: MoveInput) -> Result<(Ticket, Ticket), TicketError> {
        let _guard = self.move_lock.lock().unwrap();
        let old = self.get(key)?;
        if old.project.is_some() {
            return Err(TicketError::Limit(format!("{key} is in a project already: only a ticket of the Inbox is moved")));
        }
        if matches!(old.state, TState::Done | TState::Dropped) {
            return Err(TicketError::Limit(format!("{key} is closed: it is not moved")));
        }
        if let Some(desk) = self.desk.get().and_then(std::sync::Weak::upgrade) {
            let now = desk.summaries(std::slice::from_ref(&old));
            if now.get(key).is_some_and(|s| matches!(s.phase, Shown::Planning | Shown::Building)) {
                return Err(TicketError::Limit(format!("{key} is being worked on: stop it first")));
            }
        }
        if old.notes.len() >= MAX_NOTES {
            return Err(TicketError::Limit(format!("{key} has {MAX_NOTES} notes, the most one ticket holds")));
        }
        match input.kind {
            Kind::Note => return Err(invalid("kind: project, self or machine")),
            Kind::SelfWork if !project_name(Some(&input.project)).eq_ignore_ascii_case(super::kind::SELF_PROJECT) => {
                return Err(invalid(format!("a self ticket is for the project {} only", super::kind::SELF_PROJECT)));
            }
            _ => {}
        }
        let given = input.done_when.iter().any(|l| !l.trim().is_empty());
        let foreign = not_his(&old, !given);
        let create = Create {
            project: Some(input.project.clone()),
            title: old.title.clone(),
            description: old.description.clone(),
            state: Some(old.state),
            priority: Some(old.priority),
            labels: old.labels.clone(),
            done_when: if given { input.done_when } else { old.done_when.clone() },
            kind: Some(input.kind),
            outside_text: old.outside_text,
            carried: Carried {
                note: Some(format!("Moved here from {key} (Inbox).")),
                done_when_by_agent: !given && !old.done_when_is_owners(),
                from_phone: old.from_phone,
            },
            ..Default::default()
        };
        let on = self.desk.get().and_then(std::sync::Weak::upgrade).is_some_and(|d| d.is_on_folder(&input.project));
        let new = match foreign {
            // Saved and nothing else: no record of the queue and no plan at creation. A switch that is off means off.
            None if on => self.create_as(create, By::Owner, Mover::OwnerWindow.unless_a_phone())?,
            _ => self.create_saved(create, foreign.unwrap_or(By::Owner))?,
        };
        let note = format!("Moved to {} ({}).", new.key, project_name(new.project.as_deref()));
        let closed = self
            .update(key, Update { note: Some(note), ..Default::default() }, By::Agent)
            .and_then(|_| self.update(key, Update { state: Some(TState::Dropped), ..Default::default() }, By::Owner));
        match closed {
            Ok((old, _)) => Ok((new, old)),
            // All or nothing: the copy goes again, so a retry never makes a second one.
            Err(e) => {
                if let Err(left) = self.delete(&new.key) {
                    tracing::warn!("{key} was not moved and its copy {} stays: {}", new.key, left.message());
                }
                Err(e)
            }
        }
    }
}

/// Only KAgent's own window: a Paired device is refused whatever it has signed, and a program that holds the token sends no `Origin`.
/// (A browser writes `Origin` itself; it is not a proof of the owner, his token is.)
pub fn may_move(remote: bool, headers: &HeaderMap) -> Result<(), HttpError> {
    let origin = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok());
    if remote || origin.is_none() || !crate::socket_ticket::origin_allowed(origin, crate::paths::port()) {
        return Err(HttpError(StatusCode::FORBIDDEN, "not_the_window", "a ticket is moved to a project from KAgent's own window only".into()));
    }
    Ok(())
}

/// What the route needs of the daemon, so that a test serves the real handler with the tickets alone.
pub trait MoveState: Clone + Send + Sync + 'static {
    fn tickets(&self) -> &Tickets;
}

impl MoveState for Arc<AppState> {
    fn tickets(&self) -> &Tickets {
        &self.tickets
    }
}

impl MoveState for Arc<Tickets> {
    fn tickets(&self) -> &Tickets {
        self
    }
}

/// `POST /api/tickets/:key/move`: the answer is `{ticket, from}`.
pub async fn post<S: MoveState>(State(st): State<S>, Path(key): Path<String>, remote: Option<Extension<RemoteOrigin>>, headers: HeaderMap, Json(body): Json<Value>) -> ApiResult<Response> {
    may_move(remote.is_some(), &headers)?;
    let mut input: MoveInput = serde_json::from_value(body).map_err(|e| HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("a move is {{project, kind, doneWhen?}}: {e}")))?;
    input.project = crate::project_api::check(input.project.trim()).await?.to_string_lossy().to_string();
    let (ticket, from) = st.tickets().move_out(&key, input)?;
    Ok((StatusCode::CREATED, Json(json!({"ticket": super::http::ticket_json(&ticket), "from": super::http::ticket_json(&from)}))).into_response())
}
