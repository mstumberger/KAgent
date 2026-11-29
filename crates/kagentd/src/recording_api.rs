//! "Record for tests" (agent-loop.md G.2, api.md section 6): `PUT /api/sessions/:id/recording` switches the recording of a conversation
//! and `GET /api/sessions/:id/recording` exports it, redacted. Without `?confirm=owner-text` the owner's own words are withheld.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use kagent_core::agent::Agent;

use crate::server::{ApiResult, HttpError};
use crate::AppState;

/// The only value of `confirm`: the owner confirmed that what they typed or said goes into the export.
pub const CONFIRM: &str = "owner-text";

fn err(status: StatusCode, code: &'static str, message: impl Into<String>) -> HttpError {
    HttpError(status, code, message.into())
}

/// Switch the recording of session `id`; the answer is its meta.
pub async fn set(agent: &Arc<Agent>, id: &str, body: &Value) -> Result<kagent_core::session::SessionMeta, HttpError> {
    let on = body.as_object().and_then(|m| m.get("on")).and_then(Value::as_bool).ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid_input", "body: {\"on\": true or false}"))?;
    agent.store().meta(id).await.map_err(|_| err(StatusCode::NOT_FOUND, "not_found", format!("session {id} not found")))?;
    if agent.recorder().is_none() {
        return Err(err(StatusCode::CONFLICT, "unavailable", "recordings are not available in this process"));
    }
    agent.set_record_for_tests(id, on).await.map_err(|e| err(StatusCode::CONFLICT, "conflict", format!("{e:#}")))
}

/// The recording of session `id` as the format of `kagent_core::recording`, or 404 while nothing was recorded.
pub async fn export(agent: &Arc<Agent>, id: &str, owner_text: bool) -> Result<Value, HttpError> {
    let meta = agent.store().meta(id).await.map_err(|_| err(StatusCode::NOT_FOUND, "not_found", format!("session {id} not found")))?;
    let recorder = agent.recorder().ok_or_else(|| err(StatusCode::CONFLICT, "unavailable", "recordings are not available in this process"))?;
    let origin = if meta.origin == kagent_core::session::SessionOrigin::Voice { "voice" } else { "chat" };
    let recording = recorder.export(id, &meta.title, origin, owner_text).ok_or_else(|| err(StatusCode::NOT_FOUND, "not_found", "nothing was recorded in this conversation: switch on \"Record for tests\" first"))?;
    Ok(json!(recording))
}

pub async fn put_recording(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(set(&st.agent, &id, &body).await?).into_response())
}

pub async fn get_recording(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(query): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let confirmed = query.get("confirm").is_some_and(|c| c == CONFIRM);
    Ok(Json(export(&st.agent, &id, confirmed).await?).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_catalog::tests::agent_over;
    use kagent_core::agent::declare::Declare;
    use kagent_core::protocol::Via;

    #[tokio::test]
    async fn the_switch_and_the_export_follow_the_spec() {
        let dir = tempfile::tempdir().unwrap();
        let (agent, session) = agent_over(kagent_core::tool::ToolRegistry::new(), dir.path(), Declare::All).await;
        let refused = set(&agent, &session, &json!({"on": true})).await.unwrap_err();
        assert_eq!(refused.0, StatusCode::CONFLICT, "no recorder: no switch");
        agent.set_recorder(Arc::new(kagent_core::recording::Recorder::new(dir.path().join("recordings"))));
        assert_eq!(set(&agent, &session, &json!({"on": "yes"})).await.unwrap_err().0, StatusCode::BAD_REQUEST);
        assert_eq!(set(&agent, "nope", &json!({"on": true})).await.unwrap_err().0, StatusCode::NOT_FOUND);
        assert_eq!(export(&agent, &session, false).await.unwrap_err().0, StatusCode::NOT_FOUND, "nothing recorded yet");
        assert!(set(&agent, &session, &json!({"on": true})).await.unwrap().record_for_tests);

        agent.recorder().unwrap().turn(&session, "my words with sk-abcdef1234567890abcdef", Via::Text);
        agent.recorder().unwrap().step(&session, vec![], vec![], kagent_core::recording::RecResponse { text: "ok".into(), tool_calls: vec![] });
        let withheld = export(&agent, &session, false).await.unwrap();
        assert_eq!(withheld["turns"][0]["text"], "[owner text withheld]");
        let confirmed = export(&agent, &session, true).await.unwrap();
        assert_eq!(confirmed["turns"][0]["text"], "my words with [removed]", "the owner's words, still without the secret");
        assert!(!set(&agent, &session, &json!({"on": false})).await.unwrap().record_for_tests);
    }
}
