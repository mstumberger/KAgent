//! `GET /api/sessions/:id/context` (context.md section 2, api.md section 6): what the last model request of a conversation carried,
//! with the answer's count, or an estimate of the next request when the daemon has none (a restart, a compaction, a new session).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::server::{ApiResult, HttpError};
use crate::AppState;

pub async fn get_context(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.agent.store().meta(&id).await.map_err(|_| HttpError(StatusCode::NOT_FOUND, "not_found", format!("session {id} not found")))?;
    let view = st.agent.context_usage(&id).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")))?;
    Ok((StatusCode::OK, Json(view)).into_response())
}

#[cfg(test)]
mod tests {
    use crate::tool_catalog::tests::agent_over;
    use kagent_core::agent::declare::Declare;
    use kagent_core::protocol::{Message, ToolCall};
    use serde_json::json;

    #[tokio::test]
    async fn a_session_that_never_ran_has_an_estimate_of_its_next_request() {
        let dir = tempfile::tempdir().unwrap();
        let (agent, session) = agent_over(crate::tool_catalog::full_registry(dir.path()), dir.path(), Declare::Core).await;
        let call = ToolCall { id: "c1".into(), name: "read_file".into(), input: json!({"path": "/etc/hostname"}) };
        let stored = vec![Message::user("what is the host name?"), Message::assistant("", vec![call.clone()]), Message::tool_result(&call, "kagent-box", false), Message::assistant("It is kagent-box.", vec![])];
        agent.store().append(&session, &stored).await.unwrap();
        let view = agent.context_usage(&session).await.unwrap();
        assert!(!view.measured && view.last.is_none(), "nothing was answered: an estimate");
        assert_eq!((view.session_id.as_str(), view.messages, view.model.as_str()), (session.as_str(), 4, "fake::m"));
        assert!(view.tools > 0, "the core tools a request would declare");
        let ids: Vec<&str> = view.parts.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["tools", "messages", "toolIo"], "no system text in this rig, and no summary, reasoning or notes");
        assert_eq!(view.parts.iter().map(|p| p.tokens).sum::<u64>(), view.used);
        let v = serde_json::to_value(&view).unwrap();
        assert!(v["total"]["requests"] == 0 && v["last"].is_null() && v["compactAt"] == 0, "{v}");
        assert!(agent.context_usage("nope").await.is_err(), "an unknown session");
    }
}
