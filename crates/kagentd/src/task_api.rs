//! `GET /api/sessions/:id/task` (agent-loop.md E.5, api.md section 6): the task file of a conversation, for the block "Where it is"
//! of the work panel. A conversation without one answers an empty text (a 404 would be a console error on every opened session).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use kagent_core::agent::Agent;

use crate::server::{ApiResult, HttpError};
use crate::AppState;

/// `{text, goal, updatedAt}` of the session's task file, or `None` while it has none.
pub async fn view(agent: &Arc<Agent>, id: &str) -> Option<Value> {
    let text = agent.task_text(id).await?;
    let goal = agent.store().meta(id).await.ok().and_then(|m| m.task).map(|t| t.goal).unwrap_or_default();
    let updated: Option<chrono::DateTime<chrono::Utc>> = std::fs::metadata(agent.store().task_path(id)).and_then(|m| m.modified()).ok().map(Into::into);
    Some(json!({"text": text, "goal": goal, "updatedAt": updated}))
}

pub async fn get_task(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.agent.store().meta(&id).await.map_err(|_| HttpError(StatusCode::NOT_FOUND, "not_found", format!("session {id} not found")))?;
    let v = view(&st.agent, &id).await.unwrap_or_else(|| json!({"text": "", "goal": "", "updatedAt": null}));
    Ok((StatusCode::OK, Json(v)).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_catalog::tests::agent_over;
    use kagent_core::agent::declare::Declare;

    #[tokio::test]
    async fn a_session_with_a_task_file_answers_its_text_and_goal_and_one_without_answers_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (agent, session) = agent_over(kagent_core::tool::ToolRegistry::new(), dir.path(), Declare::All).await;
        assert!(view(&agent, &session).await.is_none(), "no file, no view");
        let mut meta = agent.store().meta(&session).await.unwrap();
        meta.task = Some(kagent_core::session::TaskMeta { goal: "clean up the logs".into(), since: 0, notes: vec![] });
        agent.store().save_meta(&meta).await.unwrap();
        std::fs::write(agent.store().task_path(&session), "# Where it is\nGoal: clean up the logs\n").unwrap();
        let v = view(&agent, &session).await.unwrap();
        assert_eq!(v["goal"], "clean up the logs");
        assert!(v["text"].as_str().unwrap().starts_with("# Where it is"));
        assert!(v["updatedAt"].is_string());
    }
}
