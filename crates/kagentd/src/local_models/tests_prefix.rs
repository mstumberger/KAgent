//! The prompt prefix stays the same between turns (local-models.md section 13C.7): a change near the start of a request makes the router
//! read the whole prompt again (19 s for 20,000 tokens, measured). Two consecutive turns of one conversation run through the real agent
//! loop, with the time note on; the model renders the OpenAI-chat body that a router gets, and the second body's system text, tools and
//! messages start with the first one's, byte for byte, up to the new message.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{ToolCall, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use kagent_providers::adapters::openai_chat;
use kagent_providers::ModelConfig;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// Renders every request as the router's body and answers from a script.
struct RouterBodies {
    bodies: Mutex<Vec<Value>>,
    script: Mutex<Vec<ModelResponse>>,
}

#[async_trait]
impl ModelClient for RouterBodies {
    async fn complete(&self, r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        let config = ModelConfig { supports_tool_call: true, ..Default::default() };
        let body = openai_chat::build_body(&openai_chat::BodyParams { model_id: "qwen4", system: &r.system, messages: &r.messages, tools: &r.tools, options: &r.options, config: &config });
        self.bodies.lock().unwrap().push(body);
        let mut script = self.script.lock().unwrap();
        Ok(if script.is_empty() { ModelResponse { text: "ok".into(), ..Default::default() } } else { script.remove(0) })
    }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

/// The messages of a body as the bytes sent, without the closing bracket.
fn open_messages(body: &Value) -> String {
    let s = serde_json::to_string(&body["messages"]).unwrap();
    s[..s.len() - 1].to_string()
}

#[tokio::test]
async fn two_consecutive_turns_share_the_prefix_up_to_the_new_message_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (events, _) = tokio::sync::broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    kagent_core::tools::discover::SearchAccess::default().register(&mut tools);
    // Turn 1 calls a tool (its result stays in the history), then answers; turn 2 answers.
    let call = ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: "tool_search".into(), input: json!({"query": "disk"}) }], ..Default::default() };
    let model = Arc::new(RouterBodies { bodies: Mutex::new(Vec::new()), script: Mutex::new(vec![call, say("The first answer."), say("The second answer.")]) });
    let cfg = AgentConfig { model_ref: "local::qwen4".into(), system_prompt: "You are KAgent.\n".into(), session_prompt: "Today: Sunday 2026-12-20.\n".into(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 65_536, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_clock_notes(true);
    for text in ["how full is the disk", "and the home folder"] {
        let SendOutcome::Started { handle, .. } = agent.send_with(&session, text.into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!("nothing runs") };
        assert_eq!(handle.wait().await.status, TurnStatus::Completed);
    }
    let bodies = model.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 3, "two requests in turn 1 (the tool call, the answer), one in turn 2");
    let (last_of_first, second) = (&bodies[1], &bodies[2]);
    assert_eq!(last_of_first["messages"][0], second["messages"][0], "the system text is the same");
    assert_eq!(serde_json::to_string(&last_of_first["tools"]).unwrap(), serde_json::to_string(&second["tools"]).unwrap(), "the tools are the same, in the same order");
    assert!(last_of_first["tools"].as_array().is_some_and(|t| !t.is_empty()), "a tool is declared: {last_of_first}");
    let (a, b) = (open_messages(last_of_first), open_messages(second));
    assert!(b.starts_with(&a), "the second turn's messages start with every byte of the first turn's last request:\n{a}\n---\n{b}");
    let first = last_of_first["messages"].as_array().unwrap().len();
    let rest = &second["messages"].as_array().unwrap()[first..];
    assert!(rest.iter().any(|m| m["role"] == "user" && m["content"].as_str().is_some_and(|c| c.contains("and the home folder"))), "the new message comes after the prefix: {rest:?}");
    // Within the first turn too: the tool call's request is the start of the answer's request.
    assert!(open_messages(&bodies[1]).starts_with(&open_messages(&bodies[0])));
}
