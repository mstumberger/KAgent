//! The owner's two routes (resources.md sections 2 and 3). `/api` only: an agent token is refused at the door, `/api/agent/*` and the
//! MCP server have no such route, and there is no tool for the model.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::audit::AuditKind;
use serde::Deserialize;

use super::machine::Machine;
use super::{audit_data, Sources};
use crate::server::HttpError;
use crate::AppState;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreeBody {
    #[serde(default)]
    pub force: bool,
}

fn sources(st: &AppState) -> Sources {
    Sources { local_models: st.local_models.clone(), providers: st.providers.clone(), keeper: st.keeper.clone(), agent: st.agent.clone(), machine: Machine::system() }
}

/// `GET /api/resources`.
pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    Json(sources(&st).read().await).into_response()
}

/// `POST /api/resources/free {force?}`: one run at a time (409), written to the audit log.
pub async fn free(State(st): State<Arc<AppState>>, body: Option<Json<FreeBody>>) -> Result<Response, HttpError> {
    let force = body.is_some_and(|b| b.force);
    let Some(outcome) = sources(&st).free_once(force).await else {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", "a run of Free GPU and memory is under way".into()));
    };
    if let Err(e) = st.audit.append(AuditKind::Resources, "owner", audit_data(force, &outcome)) {
        tracing::warn!("audit: {e:#}");
    }
    Ok(Json(outcome).into_response())
}
