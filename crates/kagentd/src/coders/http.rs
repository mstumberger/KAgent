//! The routes of coding agents (api.md section 6): the tools with their state, the profiles and the runs that wait or run;
//! and the Test of the settings page. A run is stopped through `POST /api/sessions/:id/subagents/:child/stop`.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::children::{CoderLauncher, CoderTool};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult};
use crate::AppState;

use super::Coders;

/// What `GET /api/coders` answers.
pub async fn view(coders: &Arc<Coders>) -> Value {
    let me = coders.clone();
    let tools = tokio::task::spawn_blocking(move || me.tool_states(false)).await.unwrap_or_default();
    let shipped = coders.shipped_names();
    let mut profiles: Vec<Value> = super::profiles::builtin(&coders.tool_ids()).iter().map(|p| json!({"name": p.name, "description": p.description, "builtIn": true, "source": "builtin", "tool": p.tool.id(), "mode": p.mode.id(), "model": p.model, "flags": [], "env": [], "skipPermissions": p.skip_permissions})).collect();
    let owned = coders.owner.load(&shipped);
    profiles.extend(owned.profiles.iter().map(super::owner_http::view_of));
    let mut running = Vec::new();
    if let Some(agent) = coders.agent() {
        for (parent, child) in agent.coder_runs() {
            let project = agent.store().meta(&child.id).await.ok().and_then(|m| m.project).unwrap_or_default();
            running.push(json!({"id": child.id, "parent": parent, "title": child.title, "profile": child.profile, "status": child.status, "startedAt": child.started_at, "endedAt": child.ended_at, "project": project, "tool": child.tool}));
        }
    }
    json!({"tools": tools, "profiles": profiles, "invalid": owned.invalid, "tables": super::owner_http::tables(), "skipSentence": super::owner::SKIP_SENTENCE, "running": running, "defaultProfile": coders.default_profile(), "timeoutMin": coders.settings().timeout_min})
}

pub async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(view(&st.coders).await).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestBody {
    pub tool: String,
    #[serde(default)]
    pub run: bool,
}

/// POST `/api/coders/test`: the version probe, or with `run` one short real job (the owner's subscription).
pub async fn test(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let body: TestBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{tool, run?}}: {e}")))?;
    let tool = CoderTool::parse(&body.tool).ok_or_else(|| bad_request(format!("unknown tool '{}': claude, agy, opencode or codex", body.tool)))?;
    Ok(Json(st.coders.test(tool, body.run).await).into_response())
}
