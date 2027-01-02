//! `POST /api/sessions/:id/side`, `DELETE /api/sessions/:id/side/:sideId` and `POST /api/sessions/:id/side/decline` (side-question.md
//! sections 4 and 5): a question beside the conversation, its stop, and the owner's no to its price. The work is a function over the
//! agent, tested without a server.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use kagent_core::agent::side::{SideError, SideStarted};
use kagent_core::agent::Agent;

use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

const QUESTION_CHARS: usize = 4_000;
const SHAPE: &str = "expected {question: 1 to 4000 characters, accept?: the price in micro-units the owner said yes to}";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SideBody {
    question: String,
    accept: Option<i64>,
}

/// Why nothing was sent: an error, or the price to say yes to first.
#[derive(Debug)]
pub enum NotSent {
    Error(HttpError),
    Cost(Value),
}

pub async fn ask(agent: &Arc<Agent>, id: &str, body: &Value) -> Result<SideStarted, NotSent> {
    let given: SideBody = serde_json::from_value(body.clone()).map_err(|_| NotSent::Error(bad_request(SHAPE)))?;
    let question = given.question.trim();
    if question.is_empty() || question.chars().count() > QUESTION_CHARS || given.accept.is_some_and(|a| a < 0) {
        return Err(NotSent::Error(bad_request(SHAPE)));
    }
    agent.ask_side(id, question, given.accept).await.map_err(|e| match e {
        SideError::Refused(why) => NotSent::Error(HttpError(StatusCode::CONFLICT, "conflict", why)),
        SideError::Cost { estimate_micro, currency, tokens } => {
            NotSent::Cost(json!({"error": {"code": "cost", "message": "this question costs more than the line at which the owner is asked"}, "estimateMicro": estimate_micro, "currency": currency, "tokens": tokens}))
        }
        SideError::Other(e) => NotSent::Error(match e.downcast_ref::<std::io::Error>() {
            Some(io) if io.kind() == std::io::ErrorKind::NotFound => not_found(format!("session {id} not found")),
            _ => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")),
        }),
    })
}

pub async fn post_side(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    match ask(&st.agent, &id, &body).await {
        Ok(started) => Ok((StatusCode::ACCEPTED, Json(started)).into_response()),
        Err(NotSent::Cost(price)) => Ok((StatusCode::CONFLICT, Json(price)).into_response()),
        Err(NotSent::Error(e)) => Err(e),
    }
}

pub async fn delete_side(State(st): State<Arc<AppState>>, Path((id, side)): Path<(String, String)>) -> ApiResult<Response> {
    if st.agent.side_stop(&id, &side) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(not_found("this side question is over"))
    }
}

/// Cancel on the price: the no goes into the audit log, as the yes does (side-question.md section 5).
pub async fn post_decline(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    if st.agent.side_decline(&id) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(not_found("no price of a side question waits for an answer"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use async_trait::async_trait;
    use tokio::sync::{broadcast, mpsc};
    use tokio_util::sync::CancellationToken;

    use kagent_core::agent::spend::rules::{Caps, Spent};
    use kagent_core::agent::spend::{Charge, Priced, Spend};
    use kagent_core::agent::{AgentConfig, AgentDeps};
    use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
    use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
    use kagent_core::protocol::{Message, Usage};
    use kagent_core::session::SessionStore;
    use kagent_core::tool::ToolRegistry;

    struct Says;

    #[async_trait]
    impl ModelClient for Says {
        async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
            Ok(ModelResponse { text: "yes".into(), ..Default::default() })
        }
    }

    /// Every request is over the ask line and under the caps.
    struct Dear;

    impl Spend for Dear {
        fn caps(&self) -> Caps {
            Caps { currency: "USD".into(), ask_per_request: Some(1), per_conversation_per_day: None, per_day: None }
        }
        fn price(&self, _: &str) -> Priced {
            Priced::Input(1_000_000)
        }
        fn spent(&self, _: &str) -> Spent {
            Spent::default()
        }
        fn answered(&self, _: &str, _: &str, _: &Usage) -> Charge {
            Charge { micro: None, currency: "USD".into(), estimated: false }
        }
    }

    async fn agent() -> (Arc<Agent>, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path().join("sessions")).unwrap();
        let meta = store.create("t").await.unwrap();
        store.append(&meta.id, &[Message::user("hello")]).await.unwrap();
        let (events, _) = broadcast::channel(16);
        let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
        let agent = Agent::new(AgentDeps {
            services: None,
            hooks: None,
            audit: Some(Arc::new(kagent_core::audit::AuditLog::open(&dir.path().join("audit.jsonl")).unwrap())),
            model: Arc::new(Says),
            tools: Arc::new(ToolRegistry::new()),
            permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
            broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
            store,
            events,
            config: Arc::new(move |_| cfg.clone()),
            on_rules_changed: None,
        });
        (agent, meta.id, dir)
    }

    #[tokio::test]
    async fn the_body_and_the_session_are_checked() {
        let (agent, id, _dir) = agent().await;
        for bad in [json!({}), json!({"question": "  "}), json!({"question": "x".repeat(4_001)}), json!({"question": "x", "accept": -1}), json!({"question": "x", "model": "p::other"})] {
            let Err(NotSent::Error(e)) = ask(&agent, &id, &bad).await else { panic!("{bad} was taken") };
            assert_eq!(e.0, StatusCode::BAD_REQUEST);
        }
        let Err(NotSent::Error(e)) = ask(&agent, "no-such-session", &json!({"question": "x"})).await else { panic!() };
        assert_eq!(e.0, StatusCode::NOT_FOUND, "{}", e.2);
        assert_eq!(ask(&agent, &id, &json!({"question": "x"})).await.unwrap().model, "p::m");
    }

    #[tokio::test]
    async fn a_dear_question_answers_its_price_and_goes_when_that_is_accepted() {
        let (agent, id, _dir) = agent().await;
        agent.set_spend(Arc::new(Dear));
        let Err(NotSent::Cost(price)) = ask(&agent, &id, &json!({"question": "x"})).await else { panic!("sent without asking") };
        assert_eq!((price["error"]["code"].as_str(), price["currency"].as_str()), (Some("cost"), Some("USD")));
        let accept = price["estimateMicro"].as_i64().unwrap();
        assert!(accept > 1);
        assert!(matches!(ask(&agent, &id, &json!({"question": "x", "accept": accept / 2})).await, Err(NotSent::Cost(_))), "a yes to less is no yes to this");
        ask(&agent, &id, &json!({"question": "x", "accept": accept})).await.unwrap();
    }

    /// The audit log of the test's agent: its approval records.
    fn approvals(dir: &tempfile::TempDir) -> Vec<Value> {
        let text = std::fs::read_to_string(dir.path().join("audit.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|r| r["kind"] == "approval").collect()
    }

    #[tokio::test]
    async fn cancel_on_the_price_is_recorded_once_and_only_after_a_price() {
        let (agent, id, dir) = agent().await;
        agent.set_spend(Arc::new(Dear));
        assert!(!agent.side_decline(&id), "no price was said yet");
        let Err(NotSent::Cost(price)) = ask(&agent, &id, &json!({"question": "x"})).await else { panic!("sent without asking") };
        assert!(agent.side_decline(&id));
        assert!(!agent.side_decline(&id) && !agent.side_decline("no-such-session"));
        let records = approvals(&dir);
        assert_eq!(records.len(), 1, "{records:?}");
        let data = &records[0]["data"];
        assert_eq!((records[0]["sessionId"].as_str(), data["decision"].as_str(), data["summary"].as_str(), data["model"].as_str()), (Some(id.as_str()), Some("deny"), Some("Side question"), Some("p::m")));
        assert_eq!((&data["estimateMicro"], &data["currency"], &data["tokens"]), (&price["estimateMicro"], &price["currency"], &price["tokens"]), "the daemon's own figures");
    }

    /// side-question.md section 5: the request of a side question is under the project's provider rule, as a turn's is.
    #[tokio::test]
    async fn a_side_question_of_a_ruled_project_reaches_no_provider_the_rule_refuses() {
        use kagent_core::agent::side::SideStatus;
        use kagent_core::protocol::AgentEvent;

        let r = crate::project_rules::tests::rig("custom-2::m", json!({"mode": "localOnly"})).await;
        let id = r.session(None).await;
        assert_eq!(r.turn(&id, "hello outside").await.text, "from remote");
        // Without a project the side question is answered by the same provider.
        let mut events = r.events.subscribe();
        async fn last(events: &mut broadcast::Receiver<AgentEvent>) -> (SideStatus, String, String) {
            loop {
                if let AgentEvent::SideAnswer { state, text, error, .. } = tokio::time::timeout(Duration::from_secs(20), events.recv()).await.unwrap().unwrap() {
                    if state != SideStatus::Writing {
                        return (state, text, error.unwrap_or_default());
                    }
                }
            }
        }
        ask(&r.agent, &id, &json!({"question": "which greeting was that?"})).await.unwrap();
        assert_eq!(last(&mut events).await, (SideStatus::Done, "from remote".into(), String::new()));
        assert_eq!(r.remote.count(), 2);

        // Moved into the project that allows only local providers: the question about it stays on this machine.
        r.agent.set_project(&id, Some(r.project.clone())).await.unwrap();
        // The provider layer refuses the request as it refuses a turn's: the panel gets the reason as the failure.
        ask(&r.agent, &id, &json!({"question": "the secret plan of acme?"})).await.unwrap();
        let (state, text, why) = last(&mut events).await;
        assert_eq!((state, text.as_str()), (SideStatus::Failed, ""));
        assert!(why.starts_with("not sent: project acme allows only local providers; m is at R ("), "{why}");
        assert!(!why.contains("k-0001-secret"), "{why}");
        assert_eq!(r.remote.count(), 2, "the refused provider got no connection");
        assert!(!r.remote.bodies().iter().any(|b| b.contains("secret plan")));
    }
}
