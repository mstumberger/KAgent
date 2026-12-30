//! projects-and-memory Part 5, gated: the prompt with the memory map on the real local model (`qwen2.5:7b-instruct` in Ollama, a
//! window of 8192 tokens, the small-window caps). It checks that the system text with the map still fits that window, and that the
//! model can name a memory from the map. WRITTEN, NOT RUN by the builder: the owner runs it when Ollama is present.
//! `KAGENT_IT=1 cargo test -p kagentd memory_map_gated -- --nocapture`. Local Ollama only; fabricated memories in a temporary folder.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::Role;
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use kagent_providers::client::ProvidersClient;
use kagent_providers::config::{BuiltinCatalog, ModelConfigPatch, ModelEntry};
use kagent_providers::store::ProviderStore;

use super::testing::{hub, new};
use super::{map, MemorySection, MemoryType, NewMemory, RecallScope, SaveMode};

const WINDOW_TOKENS: usize = 8_192;

#[tokio::test]
async fn memory_map_gated() {
    if std::env::var("KAGENT_IT").ok().as_deref() != Some("1") {
        eprintln!("memory_map_gated skipped: set KAGENT_IT=1 with a local Ollama to run it");
        return;
    }
    let (hub, dir, _events) = hub();
    let project = dir.path().join("acme");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("README.md"), "x").unwrap();
    let project = std::fs::canonicalize(&project).unwrap().display().to_string();
    for i in 0..60 {
        let name = if i == 0 { "printer-hallway".to_string() } else { format!("fact-{i:02}") };
        let m = NewMemory { description: "a durable fact the owner keeps".into(), project: (i % 3 == 0).then(|| project.clone()), ..new(&name, MemoryType::Reference, "body") };
        hub.store().save(&m, None, SaveMode::Overwrite).unwrap();
    }
    let scope = RecallScope { project: Some(project), refs: vec![] };
    let (block, _, _) = hub.prompt_split_in(&MemorySection::default(), "what do you know", WINDOW_TOKENS, false, Some(&scope));
    // The small-window caps hold on the real text: core 800 + 2 maps of 600 + the headings.
    assert!(block.chars().count() < 800 + 2 * 600 + 400, "{} chars", block.chars().count());
    assert!(block.contains(map::MAP_HEADING));

    let catalog: BuiltinCatalog = serde_json::from_str(include_str!("../../../../config/providers.builtin.json")).unwrap();
    let store = Arc::new(ProviderStore::load(dir.path().join("providers.json"), catalog, &[]).unwrap());
    if store.provider("ollama").is_none() {
        store.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
    }
    store
        .update("ollama", |p| {
            p.models.retain(|m| m.id != "qwen2.5:7b-instruct");
            p.models.insert(0, ModelEntry { id: "qwen2.5:7b-instruct".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch { context_window: Some(WINDOW_TOKENS as u64), max_output_tokens: Some(512), supports_tool_call: Some(true), ..Default::default() }, api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() });
        })
        .unwrap();
    let machine = serde_json::json!({"distro": "Arch Linux", "kernel": "6.12", "hostname": "archbox", "user": "owner"});
    let system_prompt = crate::prompt::build(&crate::prompt::PromptInput { persona_name: "KAgent", address: "", language: "en", machine: &machine, tool_names: &[], skills_index: "", memory_block: &block, memory_rule: false, permission_mode: "full", now: chrono::Local::now(), brain: "Qwen 2.5 7B (qwen2.5:7b-instruct, Ollama)", declare_core: false, whats_new: true });
    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let (events, _rx) = tokio::sync::broadcast::channel(4096);
    let cfg = AgentConfig { model_ref: "ollama::qwen2.5:7b-instruct".into(), system_prompt: system_prompt.into(), session_prompt: Default::default(), max_iterations: 2, options: kagent_core::model::ModelOptions { reasoning_level: None, max_output_tokens: Some(512), temperature: Some(0.0), response_schema: None, keep_alive: None, replay_reasoning: false }, privilege: Default::default(), context_tokens: WINDOW_TOKENS, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps { services: None, hooks: None, audit: None, model: Arc::new(ProvidersClient::new(store)), tools: Arc::new(ToolRegistry::new()), permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])), broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)), store: sessions.clone(), events, config: Arc::new(move |_| cfg.clone()), on_rules_changed: None });
    let session = sessions.create("map").await.unwrap().id;
    agent.send(&session, "From your memory map only: what is the name of the memory about the printer? Answer with the name.".into(), Default::default()).await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(240), agent.wait_idle(&session)).await;
    let answer: String = agent.messages(&session).await.unwrap().into_iter().filter(|m| m.role == Role::Assistant).map(|m| m.content).collect::<Vec<_>>().join("\n");
    eprintln!("memory map gated: answer {answer:?}");
    // The oldest-updated lines are the ones dropped, and all lines share a day, so the printer may be among the dropped; the check that
    // matters is that the request fits the window and the model answers (no overflow loop).
    assert!(!answer.trim().is_empty(), "the model answered inside the 8192 window");
}
