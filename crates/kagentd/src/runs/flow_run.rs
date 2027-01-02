//! A flow as a run (flows.md sections 2.6, 2.7 and 2.9, security work): the start by the owner's hand, the answer to a node, and the approval
//! cards of a flow nobody watches: such a card is answered with no at once and its node is held.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use chrono::{DateTime, Utc};
use kagent_core::permission::ApprovalRequest;
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::flow::{FlowBy, FlowStart};
use kagent_core::workflow::{Engine, Run};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;

use super::http::{redacted, run_view};
use crate::server::{bad_request, ApiResult, HttpError};
use crate::tasks::runner::{above, TaskRunner};
use crate::AppState;

pub(super) const DENIED: &str = "this flow runs with nobody there to ask: the step stops here until the owner continues it";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartBody {
    project: String,
    goal: String,
    #[serde(default)]
    session: Option<String>,
}

/// `POST /api/flows/:name/run`. The only place that says `Hand`, because only the owner's token comes here.
pub async fn start(engine: &Arc<Engine>, name: &str, body: &Value) -> Result<Run, HttpError> {
    let b: StartBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("a start of a flow is {{project, goal, session?}}: {e}")))?;
    let project = crate::project_api::check(&b.project).await?.to_string_lossy().to_string();
    Ok(engine.start_flow(FlowStart { flow: name.into(), project, goal: b.goal, origin_session: b.session, by: FlowBy::Hand }).await?)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ButtonBody {
    button: String,
    /// The `since` of the question it answers, as the run gave it.
    since: DateTime<Utc>,
}

/// `POST /api/runs/:id/nodes/:node/answer`.
pub fn answer(engine: &Arc<Engine>, id: &str, node: &str, body: &Value) -> Result<Run, HttpError> {
    let b: ButtonBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{button, since}}: {e}")))?;
    Ok(engine.answer_node(id, node, &b.button, b.since)?)
}

pub async fn post_start(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    crate::project_api::phone::may_run_in(&st, &body).await?;
    let run = start(&st.runs.engine, &name, &body).await?;
    Ok(redacted(&st, StatusCode::CREATED, run_view(&st, &run)))
}

pub async fn post_answer(State(st): State<Arc<AppState>>, Path((id, node)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = answer(&st.runs.engine, &id, &node, &body)?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

/// A card from an unattended flow, from anything below its worker or from the run its node started.
async fn card(runner: &dyn TaskRunner, engine: &Engine, card: &ApprovalRequest) {
    let Some(run) = above(runner, &card.session_id, |session| engine.unattended_flow_of(session)).await else { return };
    // Held first, so nothing goes on between the two. The words are the daemon's: a card's summary is a worker's.
    engine.hold_unattended(&run, &format!("`{}` needs your approval", card.tool));
    if runner.deny(&card.request_id, DENIED).await {
        tracing::info!(run, "denied in a flow nobody watches: {}", card.tool);
    }
}

pub fn follow_cards(runner: Arc<dyn TaskRunner>, engine: Arc<Engine>) {
    let mut events = runner.events();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(AgentEvent::ApprovalRequested(one)) => card(runner.as_ref(), &engine, &one).await,
                Ok(_) => {}
                // Events were missed: every card that waits now is looked at.
                Err(RecvError::Lagged(_)) => {
                    for one in runner.waiting_cards() {
                        card(runner.as_ref(), &engine, &one).await;
                    }
                }
                Err(RecvError::Closed) => return,
            }
        }
    });
}
