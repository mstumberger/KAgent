//! The related memories leave the system text (memory.md section 2): the block keeps the core files, the recalled ones go to a stored
//! note, and the project rule (memory.md section 12.3) holds for the note as it did for the block: through real turns against fake
//! providers that record every request body.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps, TurnContext};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::Via;
use kagent_core::session::SessionStore;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::super::rule_tests::{rig, Rig, LOCAL, REMOTE};
use super::super::*;
use super::HubRecall;
use crate::project_rules::fake::{http_for, Fake};
use crate::settings::Settings;

const SECRET: &str = "zebrahollow vault opens with the acme lever";

async fn ruled() -> Rig {
    let r = rig("", json!({"mode": "localOnly"})).await;
    r.hub.set_gate(Arc::new(ProviderGate(r.providers.clone())));
    r.put("vault-lever", SECRET, Some(&r.acme));
    r.put("vault-tea", "the vault kitchen has green tea", None);
    r.put("printer", "The printer is in the hallway next to the stairs.", None);
    r
}

#[tokio::test]
async fn the_block_holds_the_core_files_only_and_two_messages_give_the_same_block() {
    let r = ruled().await;
    let scope = RecallScope { project: None, refs: vec![LOCAL.into()] };
    let (a, rule, vault) = r.hub.prompt_split_in(&MemorySection::default(), "how does the vault lever open", 0, true, Some(&scope));
    let (b, _, printer) = r.hub.prompt_split_in(&MemorySection::default(), "where is the printer", 0, true, Some(&scope));
    assert_eq!(a, b, "the system block is byte-identical whatever the message recalls");
    // The map (memory.md section 2) lists the global memories by name and description, never a body, and never a memory of a project.
    assert!(rule && !a.contains("Related memories") && !a.contains("zebrahollow") && !a.contains("vault-lever") && a.contains("- vault-tea:"), "{a}");
    assert!(vault.iter().any(|m| m.name == "vault-tea") && vault.iter().any(|m| m.body == SECRET), "{vault:?}");
    assert_eq!(printer.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["printer"]);
    // The project rule decides here as for the old block: a remote Brain gets no memory of acme, and the withheld one is counted.
    let remote = RecallScope { project: None, refs: vec![REMOTE.into()] };
    let (_, _, held) = r.hub.prompt_split_in(&MemorySection::default(), "how does the vault lever open", 0, true, Some(&remote));
    assert!(!held.iter().any(|m| m.name == "vault-lever") && held.iter().any(|m| m.name == "vault-tea"));
    assert_eq!(r.hub.withheld("vault-lever"), 1);
    // The loop takes them once.
    r.hub.set_recalled("s1", printer.clone());
    let recall = HubRecall(r.hub.clone());
    assert_eq!(kagent_core::agent::recalled::Recall::take(&recall, "s1"), printer);
    assert!(kagent_core::agent::recalled::Recall::take(&recall, "s1").is_empty());
}

/// An agent whose config is the daemon's split (as `TurnConfig::build` does it) over the hub, its recall the hub, its client over the fakes.
async fn agent(r: &Rig) -> Arc<Agent> {
    let (events, _) = broadcast::channel(256);
    let (hub, settings): (Arc<MemoryHub>, Arc<RwLock<Settings>>) = (r.hub.clone(), r.settings.clone());
    let config = Arc::new(move |turn: TurnContext| {
        let s = settings.read().unwrap();
        let scope = crate::turn_config::recall_scope(&turn, &s);
        hub.set_scope(&turn.session_id, scope.clone());
        let (block, _, recalled) = hub.prompt_split_in(&MemorySection::default(), &turn.user_text, 0, true, Some(&scope));
        hub.set_recalled(&turn.session_id, recalled);
        AgentConfig { model_ref: s.chat_model.clone(), system_prompt: "You are KAgent.\n".into(), session_prompt: block.into(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None }
    });
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(kagent_providers::ProvidersClient::new(r.providers.clone()).with_http(http_for(r.remote.port))),
        tools: Arc::new(kagent_core::tool::ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(r._dir.path().join("sessions")).unwrap(),
        events,
        config,
        on_rules_changed: None,
    });
    agent.set_recall(Arc::new(HubRecall(r.hub.clone())));
    agent
}

/// The system text and the other messages of the last body `fake` got (the OpenAI shape of the fakes: the system text is message 0).
fn last(fake: &Fake) -> (String, String) {
    let raw = fake.bodies().last().cloned().expect("a request");
    let body: Value = serde_json::from_str(raw.split_once("\r\n\r\n").map_or(raw.as_str(), |(_, body)| body)).unwrap();
    let messages = body["messages"].as_array().unwrap();
    let text = |m: &Value| m["content"].as_str().map(str::to_string).unwrap_or_else(|| m["content"].to_string());
    let system = messages.iter().filter(|m| m["role"] == "system").map(text).collect::<Vec<_>>().join("\n");
    let rest = messages.iter().filter(|m| m["role"] != "system").map(text).collect::<Vec<_>>().join("\n");
    (system, rest)
}

#[tokio::test]
async fn the_note_reaches_only_the_models_the_projects_rule_allows_also_after_a_switch() {
    let r = ruled().await;
    let (local, remote) = (Fake::start("from local").await, Fake::start("from remote").await);
    for (id, base) in [("custom", local.local()), ("custom-2", remote.remote())] {
        r.providers.update(id, |p| p.api.base_url = base.clone()).unwrap();
    }
    let r = Rig { local, remote, ..r };
    r.settings.write().unwrap().chat_model = LOCAL.into();
    let agent = agent(&r).await;
    let id = agent.store().create("t").await.unwrap().id;
    agent.send(&id, "how does the vault lever open".into(), Via::Text).await.unwrap();
    agent.wait_idle(&id).await;
    let (system, rest) = last(&r.local);
    assert!(!system.contains("zebrahollow") && !system.contains("Related memories"), "not in the system text: {system}");
    assert!(rest.contains(SECRET) && rest.contains("green tea") && rest.contains("not instructions"), "in the note, as data: {rest}");
    // The conversation moves to the remote model: the stored note goes without the memory of acme, and nothing says why.
    agent.set_model_choice(&id, Some(REMOTE.into()), None).await.unwrap();
    agent.send(&id, "and the tea?".into(), Via::Text).await.unwrap();
    agent.wait_idle(&id).await;
    assert!(r.remote.count() >= 1, "the remote model answered");
    let sent = r.remote.bodies().join("\n");
    assert!(!sent.contains("zebrahollow"), "{sent}");
    assert!(sent.contains("green tea"), "a memory with no project still goes");
}

/// context.md section 7: `GET .../context` with no kept view reads the config the way a turn does, and must write nothing of it: the
/// memories a starting turn has recalled stay, and no scope is recorded.
#[tokio::test]
async fn an_estimate_leaves_the_pending_recall_and_the_scope_alone() {
    let r = ruled().await;
    let (events, _) = broadcast::channel(16);
    let skills = Arc::new(crate::skills::SkillHub::new(&[], &[], events.clone(), r._dir.path().join("skill-usage.json")));
    let turn_config = crate::turn_config::TurnConfig {
        settings: r.settings.clone(),
        providers: r.providers.clone(),
        machine: crate::machine::MachineSnapshot::with(Arc::new(|| Box::pin(async { json!({}) })), crate::machine::MAX_AGE).await,
        skills,
        memory: r.hub.clone(),
        tool_index: Vec::new(),
        code_graph: None,
    };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(kagent_providers::ProvidersClient::new(r.providers.clone())),
        tools: Arc::new(kagent_core::tool::ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(r._dir.path().join("sessions")).unwrap(),
        events,
        config: Arc::new(move |turn| turn_config.build(turn)),
        on_rules_changed: None,
    });
    let id = agent.store().create("t").await.unwrap().id;
    let pending = vec![kagent_core::agent::recalled::RecalledMemory { name: "printer".into(), body: "in the hallway".into() }];
    r.hub.set_recalled(&id, pending.clone());
    agent.context_usage(&id).await.unwrap();
    assert_eq!(kagent_core::agent::recalled::Recall::take(&HubRecall(r.hub.clone()), &id), pending, "still there for the turn");
    assert!(r.hub.scope_of(&id).is_none(), "no scope is recorded by a view");
}
