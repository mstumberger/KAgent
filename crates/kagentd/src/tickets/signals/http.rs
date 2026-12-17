//! The routes of section 15: the owner's token only (the door refuses an agent token with 403; the `tickets` tool has no such action).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use super::record::remember;
use super::ProposalKind;
use crate::server::{ApiResult, HttpError};
use crate::tickets::desk::Trigger;
use crate::tickets::{By, Tickets, Update};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Accept,
    Refuse,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    id: String,
    action: Action,
}

/// The answer, computed off the async workers (it reads files and looks at the disk) and within a time limit.
async fn answer_of(tickets: &Arc<Tickets>) -> Result<super::Answer, HttpError> {
    let t = tickets.clone();
    let work = tokio::task::spawn_blocking(move || t.signals(Utc::now()));
    match tokio::time::timeout(std::time::Duration::from_secs(10), work).await {
        Ok(Ok(a)) => Ok(a),
        Ok(Err(e)) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the signals could not be computed: {e}"))),
        Err(_) => Err(HttpError(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "the signals took too long: try again".into())),
    }
}

/// `GET /api/tickets/signals`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(answer_of(&st.tickets).await?).into_response())
}

/// `POST /api/tickets/signals/set-aside {}`: the owner's click on a damaged record (tickets.md section 15). The answer names where it went.
pub async fn post_set_aside(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    if body.as_object().is_none_or(|o| !o.is_empty()) {
        return Err(HttpError(StatusCode::BAD_REQUEST, "invalid_input", "expected {}".into()));
    }
    let aside = st.tickets.set_aside_record(Utc::now())?;
    Ok(Json(json!({"ok": true, "setAside": aside.file_name().map(|n| n.to_string_lossy().to_string())})).into_response())
}

/// `POST /api/tickets/proposals {id, action}`.
pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: Body = serde_json::from_value(body).map_err(|e| HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("expected {{id, action: accept or refuse}}: {e}")))?;
    resolve(&st.tickets, &b.id, matches!(b.action, Action::Accept)).await.map(|v| Json(v).into_response())
}

/// The owner's answer to one proposal. A proposal that is not in the answer now (gone, or never made) is 404.
pub(super) async fn resolve(tickets: &Arc<Tickets>, id: &str, accept: bool) -> Result<Value, HttpError> {
    let now = answer_of(tickets).await?;
    let Some(p) = now.proposals.into_iter().find(|p| p.id == id) else {
        return Err(HttpError(StatusCode::NOT_FOUND, "not_found", format!("no proposal {id}")));
    };
    if !accept {
        let _guard = tickets.lock.lock().unwrap();
        let mut r = tickets.record()?;
        remember(&mut r.refused, id);
        tickets.save_record(&r)?;
        return Ok(json!({"ok": true}));
    }
    match p.kind {
        ProposalKind::Priority => {
            let to: crate::tickets::Priority = serde_json::from_value(Value::String(p.to.clone().unwrap_or_default())).map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
            let (t, _) = tickets.update(&p.key, Update { priority: Some(to), ..Default::default() }, By::Owner)?;
            Ok(json!({"ok": true, "ticket": super::super::http::ticket_json(&t)}))
        }
        ProposalKind::Plan => {
            let desk = tickets.desk().ok_or_else(|| HttpError(StatusCode::CONFLICT, "conflict", "no desk in this process".into()))?;
            desk.start(&p.key, Trigger::Click, None).await?;
            Ok(json!({"ok": true}))
        }
    }
}
