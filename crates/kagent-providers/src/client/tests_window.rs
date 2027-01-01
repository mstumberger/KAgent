//! resources.md section 1 on a fresh store: a router's model that was never loaded has a window in the router's model list, so a
//! request it cannot take is not sent to it. A fake on loopback only. FIXTURE: `status.args` as observed with b13435, shortened.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, TurnStatus};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::tests_llama::{fake, owner_store, Llama};
use super::*;

/// One turn of 6,000 tokens and more on `custom::m`, listed by its router with `args`; the next model is on another server.
async fn turn(args: Option<Value>) -> (TurnStatus, Vec<String>, Arc<Llama>, Arc<Llama>) {
    let (base, small) = fake(1_000_000, None).await;
    let (other, big) = fake(1_000_000, None).await;
    let status = match args {
        Some(args) => json!({"value": "unloaded", "args": args}),
        None => json!({"value": "unloaded"}),
    };
    *small.models.lock().unwrap() = Some(json!({"data": [{"id": "m", "status": status}]}));
    let dir = tempfile::tempdir().unwrap();
    let store = owner_store(dir.path(), &base, "", Default::default());
    let next = store.add_from_template("custom", Some("next".into()), Some(other), Some(String::new()), Default::default(), Some(ApiType::OpenaiChatCompletions)).unwrap();
    store.update(&next.id, |p| p.models.push(crate::config::ModelEntry { id: "m".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() })).unwrap();

    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = sessions.create("t").await.unwrap().id;
    let (events, mut rx) = broadcast::channel(256);
    let cfg = AgentConfig { model_ref: "custom::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 4_096, fallback_model_ref: format!("{}::m", next.id), fallback_context_tokens: 32_768, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(ProvidersClient::new(store).with_server_facts()),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: sessions,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let SendOutcome::Started { handle, .. } = agent.send(&session, "word ".repeat(5_000), Default::default()).await.unwrap() else { panic!("starts") };
    let result = handle.wait().await;
    let warnings = Mutex::new(Vec::new());
    while let Ok(ev) = rx.try_recv() {
        if let AgentEvent::Notice { level, text, .. } = ev {
            if level == "warn" {
                warnings.lock().unwrap().push(text);
            }
        }
    }
    (result.status, warnings.into_inner().unwrap(), small, big)
}

#[tokio::test]
async fn an_unloaded_model_whose_listed_window_is_too_small_gets_no_request() {
    let (status, warnings, small, big) = turn(Some(json!(["llama-server", "--alias", "m", "--ctx-size", "4096"]))).await;
    assert_eq!(status, TurnStatus::Completed);
    assert!(small.bodies.lock().unwrap().is_empty(), "no chat request, so nothing is loaded");
    assert_eq!(big.bodies.lock().unwrap().len(), 1);
    assert!(warnings.iter().any(|w| w.starts_with("m has a context of 4,096 tokens") && w.contains("Answering with m.")), "{warnings:?}");
}

#[tokio::test]
async fn a_model_listed_without_args_is_asked_as_before() {
    let (status, _, small, big) = turn(None).await;
    assert_eq!(status, TurnStatus::Completed);
    assert_eq!((small.bodies.lock().unwrap().len(), big.bodies.lock().unwrap().len()), (1, 0));
}

#[tokio::test]
async fn a_router_under_the_custom_template_is_asked_for_its_facts_only_after_the_request() {
    let (status, _, small, big) = turn(Some(json!(["llama-server", "--alias", "m", "--ctx-size", "32768"]))).await;
    assert_eq!(status, TurnStatus::Completed);
    assert_eq!((small.bodies.lock().unwrap().len(), big.bodies.lock().unwrap().len()), (1, 0));
    let heads = small.heads.lock().unwrap().clone();
    let at = |start: &str| heads.iter().position(|h| h.starts_with(start));
    let (chat, props) = (at("POST /v1/chat/completions").unwrap(), at("GET /props?model="));
    assert!(props.is_none_or(|p| p > chat), "a look-up before the request could load or wait for a model: {heads:?}");
    assert!(heads.iter().filter(|h| h.starts_with("GET /props?model=")).all(|h| h.contains("autoload=false")), "{heads:?}");
}
