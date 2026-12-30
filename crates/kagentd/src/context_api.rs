//! `GET /api/sessions/:id/context` (context.md section 2, api.md section 6): what the last model request of a conversation carried,
//! with the answer's count, or an estimate of the next request when the daemon has none (a restart, a compaction, a new session).

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::context_detail::ContextDetail;
use kagent_core::agent::context_view::ContextUsage;
use serde::Deserialize;
use serde_json::Value;

use crate::server::{ApiResult, HttpError};
use crate::AppState;

#[derive(Deserialize)]
pub struct ContextQuery {
    /// `1`: the view with its groups and what was not sent (context.md section 8).
    detail: Option<String>,
}

/// The view, with the detail's `groups` and `notSent` when it was asked for.
fn answer(view: &ContextUsage, detail: Option<&ContextDetail>) -> serde_json::Result<Value> {
    let mut out = serde_json::to_value(view)?;
    if let (Some(detail), Value::Object(map)) = (detail, &mut out) {
        if let Value::Object(more) = serde_json::to_value(detail)? {
            map.extend(more);
        }
    }
    Ok(out)
}

pub async fn get_context(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(query): Query<ContextQuery>) -> ApiResult<Response> {
    st.agent.store().meta(&id).await.map_err(|_| HttpError(StatusCode::NOT_FOUND, "not_found", format!("session {id} not found")))?;
    let internal = |e: String| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e);
    let (view, detail) = st.agent.context_with_detail(&id).await.map_err(|e| internal(format!("{e:#}")))?;
    let body = answer(&view, (query.detail.as_deref() == Some("1")).then_some(&detail)).map_err(|e| internal(e.to_string()))?;
    Ok((StatusCode::OK, Json(body)).into_response())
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
        assert_eq!(ids, ["system", "tools", "messages", "toolIo"], "no system text in this rig but the mark's sentence, and no summary, reasoning or notes");
        assert_eq!(view.parts.iter().map(|p| p.tokens).sum::<u64>(), view.used);
        let v = serde_json::to_value(&view).unwrap();
        assert!(v["total"]["requests"] == 0 && v["last"].is_null() && v["compactAt"] == 0, "{v}");
        assert!(agent.context_usage("nope").await.is_err(), "an unknown session");

        // The plain answer has the fields of the view and no others; `detail=1` adds two.
        let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>();
        let (view, detail) = agent.context_with_detail(&session).await.unwrap();
        let plain = super::answer(&view, None).unwrap();
        let of_today = ["at", "compactAt", "cost", "last", "measured", "messages", "model", "parts", "sessionId", "tools", "total", "used", "window"];
        assert_eq!(keys(&plain), of_today.iter().map(|s| s.to_string()).collect());
        let detailed = super::answer(&view, Some(&detail)).unwrap();
        assert_eq!(keys(&detailed).difference(&keys(&plain)).collect::<Vec<_>>(), ["groups", "notSent"]);
        let groups: Vec<&str> = detailed["groups"].as_array().unwrap().iter().map(|g| g["part"].as_str().unwrap()).collect();
        assert_eq!(groups, view.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), "one group for each part, also of an estimate");
    }
}
