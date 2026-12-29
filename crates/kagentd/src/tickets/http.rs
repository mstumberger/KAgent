//! The routes of the tickets (tickets.md section 4, api.md section 12). The work is in functions over the store,
//! tested without a server; the handlers wrap them.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::{ops::Listing, By, Create, Filter, Mover, State as TState, TicketError, Tickets, Update};
use crate::server::{ApiResult, HttpError};
use crate::AppState;

impl From<TicketError> for HttpError {
    fn from(e: TicketError) -> Self {
        match e {
            TicketError::Invalid(m) => HttpError(StatusCode::BAD_REQUEST, "invalid_input", m),
            TicketError::NotFound(m) => HttpError(StatusCode::NOT_FOUND, "not_found", m),
            TicketError::Limit(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
            TicketError::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
            TicketError::NotReady { text, .. } => HttpError(StatusCode::BAD_REQUEST, "not_ready", text),
        }
    }
}

fn shape_error(what: &str, e: serde_json::Error) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("{what}: {e}"))
}

/// The filter of `GET /api/tickets` from its query.
pub fn filter_of(q: &HashMap<String, String>) -> Result<Filter, TicketError> {
    let state = match q.get("state").map(String::as_str).filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => Some(serde_json::from_value::<TState>(Value::String(s.into())).map_err(|_| {
            super::invalid(format!("state: one of {}", TState::ALL.iter().map(|s| s.word()).collect::<Vec<_>>().join(", ")))
        })?),
    };
    let get = |k: &str| q.get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    Ok(Filter { project: get("project"), state, label: get("label"), text: get("q") })
}

/// A ticket as the routes send it: the stored fields and `missing`, computed on the way out and left out while empty (factory.md section 8.3).
pub fn ticket_json(t: &super::Ticket) -> Value {
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    let missing = t.missing();
    if let (Some(o), false) = (v.as_object_mut(), missing.is_empty()) {
        o.insert("missing".into(), super::kind::missing_json(&missing));
    }
    v
}

pub fn listing_json(l: &Listing) -> Value {
    json!({"projects": l.projects, "tickets": l.tickets.iter().map(ticket_json).collect::<Vec<_>>()})
}

/// Whether a move to todo starts a plan, per listed project, by the daemon's own match of folders (factory.md section 12.11).
pub fn mark_switches(l: &mut Listing, desk: &super::desk::Desk) {
    for p in &mut l.projects {
        p.auto_start = p.path.as_deref().map(|folder| desk.is_on_folder(folder));
    }
}

/// The desk's word on each listed ticket (factory.md section 12.11), so that a board makes one request.
pub fn with_desk(listing: &mut Value, desk: &HashMap<String, super::desk::why::Summary>) {
    for t in listing["tickets"].as_array_mut().into_iter().flatten() {
        if let Some(s) = t["key"].as_str().and_then(|k| desk.get(k)) {
            t["desk"] = serde_json::to_value(s).unwrap_or(Value::Null);
        }
    }
}

/// The body of `POST /api/tickets/check`: a draft, nothing stored.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CheckInput {
    #[serde(default)]
    kind: Option<super::Kind>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    done_when: Vec<String>,
}

/// What a draft still lacks, by the same rule as `create`.
pub fn check(body: &Value) -> Result<Value, HttpError> {
    let i: CheckInput = serde_json::from_value(body.clone()).map_err(|e| shape_error("a check is {kind?, project?, doneWhen?}", e))?;
    let has_project = i.project.as_deref().is_some_and(|p| !p.trim().is_empty());
    let missing = super::kind::missing(i.kind, has_project, &i.done_when);
    Ok(json!({"ready": missing.is_empty(), "missing": super::kind::missing_json(&missing)}))
}

/// `POST /api/tickets`: the folder must exist (the check of sidebar.md section 3); it is stored canonical.
pub async fn create(tickets: &Arc<Tickets>, body: &Value) -> Result<super::Ticket, HttpError> {
    let mut input: Create = serde_json::from_value(body.clone()).map_err(|e| shape_error("a ticket is {title, description?, state?, priority?, labels?, parent?, links?, assignee?, doneWhen?, project?}", e))?;
    if let Some(p) = input.project.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        input.project = Some(crate::project_api::check(p).await?.to_string_lossy().to_string());
    } else {
        input.project = None;
    }
    // Only the owner's token reaches this handler (the door refuses an agent token): the owner in the window, or his phone.
    Ok(tickets.create_as(input, By::Owner, Mover::OwnerWindow.unless_a_phone())?)
}

pub fn change(tickets: &Tickets, key: &str, body: &Value) -> Result<super::Ticket, HttpError> {
    let input: Update = serde_json::from_value(body.clone()).map_err(|e| shape_error("expected any of title, description, state, priority, labels, parent, links, assignee, doneWhen, note, textIsMine", e))?;
    Ok(tickets.update_as(key, input, By::Owner, Mover::OwnerWindow.unless_a_phone())?.0)
}

pub async fn get(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let filter = filter_of(&q)?;
    let mut listing = st.tickets.list(&filter);
    mark_switches(&mut listing, &st.desk);
    let mut out = listing_json(&listing);
    with_desk(&mut out, &st.desk.summaries(&listing.tickets));
    Ok(Json(out).into_response())
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::CREATED, Json(ticket_json(&create(&st.tickets, &body).await?))).into_response())
}

pub async fn put(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(ticket_json(&change(&st.tickets, &key, &body)?)).into_response())
}

/// `POST /api/tickets/check`.
pub async fn post_check(Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(check(&body)?).into_response())
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> ApiResult<Response> {
    st.tickets.delete(&key)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The local stores copied for `related::compute` (tickets.md section 11): bounded, newest first, nothing written.
pub async fn related_sources(st: &AppState, of: &super::Ticket) -> super::related::Sources {
    use super::related::{ChangeRef, RunRef, SessionRef, Sources};
    let project = of.project.clone().unwrap_or_else(|| "inbox".into());
    let tickets = st.tickets.list(&Filter { project: Some(project), ..Default::default() }).tickets;
    let runs = match of.project.as_deref() {
        Some(p) => st
            .runs
            .engine
            .list(Some(p))
            .iter()
            .map(|r| RunRef {
                id: r.id.clone(),
                title: r.title.clone(),
                goal: r.goal.clone(),
                state: format!("{:?}", r.state).to_lowercase(),
                ticket: r.ticket.clone(),
                tasks: r.tasks.iter().filter_map(|t| t.ka_ticket.clone().map(|k| (t.id.clone(), k))).collect(),
                origin_session: r.origin_session.clone(),
                run_session: r.run_session.clone(),
            })
            .collect(),
        None => Vec::new(),
    };
    let mut metas = st.agent.store().list().await.unwrap_or_default();
    metas.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    let sessions = metas.into_iter().take(200).map(|m| SessionRef { id: m.id, title: m.title, summary: m.summary.unwrap_or_default() }).collect();
    let changes = st.services.journal.list(300).into_iter().map(|c| ChangeRef { id: c.id, session: c.session_id, summary: c.summary }).collect();
    Sources { tickets, runs, sessions, changes }
}

/// `GET /api/tickets/:key/related`.
pub async fn related(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> ApiResult<Response> {
    let of = st.tickets.get(&key)?;
    let src = related_sources(&st, &of).await;
    Ok(Json(super::related::compute(&of, &src)).into_response())
}

/// `POST /api/tickets/:key/align`: the owner's answer to one mark. An agent token never gets here (the door refuses it).
pub async fn align(State(st): State<Arc<AppState>>, Path(key): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let input: super::align::AlignInput = serde_json::from_value(body).map_err(|e| shape_error("expected {mark, action: accept or dismiss}", e))?;
    Ok(Json(ticket_json(&st.tickets.align(&key, &input)?)).into_response())
}
