//! `POST /api/sessions/:id/workflow` (flows.md section 1): the workflow a conversation has chosen. Only the name is kept; starting the
//! run stays `POST /api/runs`. The work is a function over the agent and the definitions, so it is tested without a server.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use kagent_core::agent::Agent;
use kagent_core::session::SessionOrigin;

use crate::runs::Runs;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

const SHAPE: &str = "expected {\"name\": \"<workflow>\"} or {\"name\": null}";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Body {
    name: Value,
}

/// `None` clears the choice.
fn name_of(body: &Value) -> Result<Option<String>, HttpError> {
    let b: Body = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("{SHAPE}: {e}")))?;
    match b.name {
        Value::Null => Ok(None),
        Value::String(name) => Ok(Some(name)),
        _ => Err(bad_request(SHAPE)),
    }
}

fn not_found(message: String) -> HttpError {
    HttpError(StatusCode::NOT_FOUND, "not_found", message)
}

/// Set or clear the workflow of session `id`; the answer is what is chosen now. Every check runs before anything is written.
pub async fn set(agent: &Arc<Agent>, runs: &Runs, id: &str, body: &Value) -> Result<Option<String>, HttpError> {
    let name = name_of(body)?;
    let current = agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    if current.origin == SessionOrigin::Subagent {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", "the session of a subagent is read-only: it takes no workflow".into()));
    }
    if let Some(name) = &name {
        runs.definition(name).map_err(|HttpError(_, _, message)| not_found(message))?;
    }
    let meta = agent.set_workflow(id, name).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")))?;
    Ok(meta.workflow)
}

pub async fn post_workflow(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let workflow = set(&st.agent, &st.runs, &id, &body).await?;
    Ok(Json(json!({ "workflow": workflow })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use kagent_core::agent::{AgentConfig, AgentDeps};
    use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
    use kagent_core::protocol::AgentEvent;
    use kagent_core::session::SessionStore;
    use kagent_core::tool::ToolRegistry;

    use crate::runs::tests::{rig_with, Hang};

    fn agent_in(dir: &std::path::Path) -> (Arc<Agent>, tokio::sync::broadcast::Receiver<AgentEvent>, SessionStore) {
        let store = SessionStore::new(dir).unwrap();
        let (events, rx) = tokio::sync::broadcast::channel(16);
        let cfg = AgentConfig { model_ref: "fake::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
        let agent = Agent::new(AgentDeps {
            services: None,
            hooks: None,
            audit: None,
            model: Arc::new(Hang),
            tools: Arc::new(ToolRegistry::new()),
            permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
            broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
            store: store.clone(),
            events,
            config: Arc::new(move |_| cfg.clone()),
            on_rules_changed: None,
        });
        (agent, rx, store)
    }

    async fn refused(agent: &Arc<Agent>, runs: &Runs, id: &str, body: Value) -> (StatusCode, &'static str, String) {
        let HttpError(status, code, message) = set(agent, runs, id, &body).await.unwrap_err();
        (status, code, message)
    }

    #[tokio::test]
    async fn the_route_keeps_a_workflow_that_exists_and_says_so() {
        let (runs, _runs_dir) = rig_with(Arc::new(Hang)).await;
        let dir = tempfile::tempdir().unwrap();
        let (agent, mut events, store) = agent_in(dir.path());
        let id = store.create("t").await.unwrap().id;

        assert_eq!(set(&agent, &runs, &id, &json!({"name": "plan-only"})).await.ok(), Some(Some("plan-only".to_string())));
        assert_eq!(store.meta(&id).await.unwrap().workflow.as_deref(), Some("plan-only"), "kept on disk");
        let AgentEvent::SessionMetaChanged { session_id, meta } = events.try_recv().unwrap() else { panic!("the change is said with sessionMetaChanged") };
        assert_eq!((session_id.as_str(), serde_json::to_value(&meta).unwrap()["workflow"].clone()), (id.as_str(), json!("plan-only")), "the session's JSON carries it");
        set(&agent, &runs, &id, &json!({"name": "plan-only"})).await.ok().unwrap();
        assert!(events.try_recv().is_err(), "no event when nothing changes");

        // Refused, and nothing is written.
        let unknown = refused(&agent, &runs, &id, json!({"name": "nope"})).await;
        assert!((unknown.0, unknown.1) == (StatusCode::NOT_FOUND, "not_found") && unknown.2.contains("no workflow 'nope'"), "{}", unknown.2);
        assert_eq!(refused(&agent, &runs, &id, json!({"name": "../x"})).await.0, StatusCode::NOT_FOUND);
        for body in [json!({}), json!({"name": 3}), json!({"name": "plan-only", "goal": "g"}), json!("plan-only")] {
            assert_eq!(refused(&agent, &runs, &id, body.clone()).await.0, StatusCode::BAD_REQUEST, "{body}");
        }
        assert_eq!(refused(&agent, &runs, "no-such-session", json!({"name": "plan-only"})).await.0, StatusCode::NOT_FOUND);
        assert_eq!(store.meta(&id).await.unwrap().workflow.as_deref(), Some("plan-only"));
        assert!(events.try_recv().is_err());

        assert_eq!(set(&agent, &runs, &id, &json!({"name": null})).await.ok(), Some(None));
        assert_eq!(store.meta(&id).await.unwrap().workflow, None);
        let AgentEvent::SessionMetaChanged { meta, .. } = events.try_recv().unwrap() else { panic!("cleared is said too") };
        assert_eq!(serde_json::to_value(&meta).unwrap().get("workflow"), Some(&Value::Null), "null is sent, so a window clears its copy");

        let child = store.create_with("sub", SessionOrigin::Subagent, Some(id.clone())).await.unwrap().id;
        assert_eq!(refused(&agent, &runs, &child, json!({"name": "plan-only"})).await.0, StatusCode::CONFLICT);
    }
}
