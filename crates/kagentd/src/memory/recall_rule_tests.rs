//! A ruled project's memories are recalled only into turns its rule allows (memory.md section 12.3): the prompt, `memory_search`,
//! `memory_get`, the live voice context; through a real turn against fake providers that record every request body.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps, TurnContext};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::Via;
use kagent_core::session::SessionStore;
use kagent_core::tool::{Tool, ToolContext};
use serde_json::json;
use tokio::sync::broadcast;

use super::rule_tests::{rig, Rig, LOCAL, REMOTE};
use super::*;
use crate::project_rules::fake::{http_for, Fake};
use crate::settings::Settings;

/// The words only the memory of acme holds: never in a message, so a body that has them got the memory.
const SECRET: &str = "zebrahollow vault opens with the acme lever";

fn scope(project: Option<&str>, refs: &[&str]) -> RecallScope {
    RecallScope { project: project.map(String::from), refs: refs.iter().map(|r| r.to_string()).collect() }
}

/// A rig with the gate installed, the memory of acme (under `rule`) and one memory with no project.
async fn ruled(rule: serde_json::Value) -> Rig {
    let r = rig("", rule).await;
    r.hub.set_gate(Arc::new(ProviderGate(r.providers.clone())));
    r.put("vault-lever", SECRET, Some(&r.acme));
    r.put("vault-tea", "the vault kitchen has green tea", None);
    r
}

fn related(r: &Rig, scope: Option<&RecallScope>) -> String {
    r.hub.prompt_parts_in(&MemorySection::default(), "how does the vault lever open", 0, true, scope).0
}

async fn call_in(tool: &dyn Tool, session: &str, input: serde_json::Value) -> (bool, String) {
    let mut ctx = ToolContext::standalone(Duration::from_secs(5), 200_000);
    ctx.session_id = session.into();
    let out = tool.call(input, ctx).await.unwrap();
    (out.is_error, out.content)
}

#[tokio::test]
async fn a_ruled_memory_goes_only_into_turns_whose_every_model_its_rule_allows() {
    let r = ruled(json!({"mode": "localOnly"})).await;
    let other = r._dir.path().join("beta");
    std::fs::create_dir_all(&other).unwrap();
    let beta = other.display().to_string();
    for (what, scope, recalled) in [
        ("no project, a remote Brain", Some(scope(None, &[REMOTE])), false),
        ("no project, a local Brain", Some(scope(None, &[LOCAL])), true),
        ("no project, a local Brain with a remote fallback", Some(scope(None, &[LOCAL, REMOTE])), false),
        ("another project without a rule, a remote Brain", Some(scope(Some(&beta), &[REMOTE])), false),
        ("acme's own turn: the remote model is refused by its rule anyway", Some(scope(Some(&r.acme), &[LOCAL, REMOTE])), true),
        ("no model resolves", Some(scope(None, &["nobody::x"])), false),
        ("no scope (outside a turn)", None, false),
    ] {
        let block = related(&r, scope.as_ref());
        assert_eq!(block.contains(SECRET), recalled, "{what}: {block}");
        assert!(block.contains("green tea"), "{what}: a memory with no project is recalled everywhere");
    }
    assert_eq!(r.hub.withheld("vault-lever"), 5, "each turn it was kept out of is counted");
    assert_eq!(r.hub.withheld("vault-tea"), 0);
    let page = crate::memory::http::overview(&r.hub);
    assert_eq!(page.memories.iter().find(|m| m.name == "vault-lever").unwrap().withheld, Some(5));
    assert_eq!(page.stats.withheld, 5);

    // A rule of `any` lets it everywhere; rules that cannot be read let it nowhere.
    r.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&r.acme: {"mode": "any"}}}})).unwrap();
    assert!(related(&r, Some(&scope(None, &[REMOTE]))).contains(SECRET));
    r.providers.set_rule_source(Arc::new(|_| Err("the settings file is broken".into())));
    assert!(!related(&r, Some(&scope(None, &[LOCAL]))).contains(SECRET), "fail closed");
}

#[tokio::test]
async fn the_tools_of_a_disallowed_turn_find_nothing_of_the_project_and_say_nothing_about_it() {
    let r = ruled(json!({"mode": "localOnly"})).await;
    let tools = r.hub.tools();
    let tool = |name: &str| tools.iter().find(|t| t.contract().name == name).unwrap().clone();
    r.hub.set_scope("s-remote", scope(None, &[REMOTE]));
    r.hub.set_scope("s-acme", scope(Some(&r.acme), &[LOCAL]));

    let (_, said) = call_in(tool("memory_search").as_ref(), "s-remote", json!({"query": "vault lever zebrahollow"})).await;
    assert!(!said.contains("zebrahollow") && !said.contains("vault-lever"), "{said}");
    assert!(!said.to_lowercase().contains("withheld") && !said.contains("rule") && !said.contains("acme"), "nothing about what was kept out: {said}");
    let (error, said) = call_in(tool("memory_get").as_ref(), "s-remote", json!({"name": "vault-lever"})).await;
    assert!(error && said == "there is no memory named 'vault-lever'", "as one that does not exist: {said}");
    // A tool outside any turn's scope: fail closed.
    let (_, said) = call_in(tool("memory_search").as_ref(), "", json!({"query": "vault lever zebrahollow"})).await;
    assert!(!said.contains("zebrahollow"), "{said}");
    assert_eq!(r.hub.withheld("vault-lever"), 3, "counted for the owner's page");

    let (_, said) = call_in(tool("memory_search").as_ref(), "s-acme", json!({"query": "vault lever zebrahollow"})).await;
    assert!(said.contains("zebrahollow"), "acme's own turn: {said}");
    let (error, said) = call_in(tool("memory_get").as_ref(), "s-acme", json!({"name": "vault-lever"})).await;
    assert!(!error && said.contains("zebrahollow"), "{said}");
}

#[tokio::test]
async fn the_live_voice_context_and_vocabulary_leave_out_a_memory_of_a_ruled_project() {
    let r = ruled(json!({"mode": "allow", "providers": ["custom"]})).await;
    let beta = r._dir.path().join("beta").display().to_string();
    r.put("vault-beta", "the vault of beta has a zebrahollow door", Some(&beta));
    let found: Vec<String> = r.hub.search_unruled("vault zebrahollow", 8).into_iter().map(|m| m.name).collect();
    assert!(!found.contains(&"vault-lever".to_string()), "{found:?}");
    assert!(found.contains(&"vault-beta".to_string()), "a project without a rule is not restricted: {found:?}");
    let lever = r.hub.get("vault-lever").unwrap();
    assert!(!r.hub.unruled(&lever) && r.hub.unruled(&r.hub.get("vault-tea").unwrap()));
    r.providers.set_rule_source(Arc::new(|_| Err("broken".into())));
    assert!(!r.hub.unruled(&r.hub.get("vault-beta").unwrap()), "rules that cannot be read: fail closed");
}

#[test]
fn a_turns_scope_is_its_project_and_every_model_its_text_may_reach() {
    let mut s = Settings::defaults();
    s.chat_model = LOCAL.into();
    s.fallback_model = REMOTE.into();
    s.fast_model = LOCAL.into();
    let turn = TurnContext { session_id: "s".into(), user_text: "hi".into(), project: Some("/w/acme".into()), model_ref: "route::main".into(), ..Default::default() };
    let got = crate::turn_config::recall_scope(&turn, &s);
    assert_eq!(got, scope(Some("/w/acme"), &["route::main", LOCAL, REMOTE]), "the conversation's model first, each once");
}

/// A turn of the agent: the daemon's recall over the hub, the provider client over the fakes.
struct Turns {
    agent: Arc<Agent>,
    local: Fake,
    remote: Fake,
    acme: String,
    _rig: Rig,
}

async fn turns(chat: &str) -> Turns {
    let r = ruled(json!({"mode": "localOnly"})).await;
    let (local, remote) = (Fake::start("from local").await, Fake::start("from remote").await);
    // The chat providers: the same ids as the rig's, at the chat fakes.
    for (id, base) in [("custom", local.local()), ("custom-2", remote.remote())] {
        r.providers.update(id, |p| p.api.base_url = base.clone()).unwrap();
    }
    r.settings.write().unwrap().chat_model = chat.into();
    let (events, _) = broadcast::channel(256);
    let (hub, settings): (Arc<MemoryHub>, Arc<RwLock<Settings>>) = (r.hub.clone(), r.settings.clone());
    let config = Arc::new(move |turn: TurnContext| {
        let s = settings.read().unwrap();
        let scope = crate::turn_config::recall_scope(&turn, &s);
        hub.set_scope(&turn.session_id, scope.clone());
        let (block, _) = hub.prompt_parts_in(&MemorySection::default(), &turn.user_text, 0, true, Some(&scope));
        AgentConfig { model_ref: s.chat_model.clone(), system_prompt: block.into(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None }
    });
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(kagent_providers::ProvidersClient::new(r.providers.clone()).with_http(http_for(remote.port))),
        tools: Arc::new(kagent_core::tool::ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(r._dir.path().join("sessions")).unwrap(),
        events,
        config,
        on_rules_changed: None,
    });
    Turns { agent, local, remote, acme: r.acme.clone(), _rig: r }
}

impl Turns {
    async fn turn(&self, project: Option<&str>, own_model: Option<&str>) {
        let id = self.agent.store().create("t").await.unwrap().id;
        self.agent.set_project(&id, project.map(String::from)).await.unwrap();
        if own_model.is_some() {
            self.agent.set_model_choice(&id, own_model.map(String::from), None).await.unwrap();
        }
        self.agent.send(&id, "how does the vault lever open".into(), Via::Text).await.unwrap();
        self.agent.wait_idle(&id).await;
    }
}

#[tokio::test]
async fn a_turn_with_no_project_and_a_remote_brain_never_sends_the_projects_memory() {
    let t = turns(REMOTE).await;
    t.turn(None, None).await;
    assert!(t.remote.count() >= 1, "the turn was answered by the remote model");
    let sent = t.remote.bodies().join("\n");
    assert!(sent.contains("green tea") && !sent.contains("zebrahollow"), "{sent}");
}

#[tokio::test]
async fn a_conversations_own_remote_model_is_part_of_the_turns_scope() {
    // The chat model is local, the conversation chose the remote one: the memory stays out of that turn.
    let t = turns(LOCAL).await;
    t.turn(None, Some(REMOTE)).await;
    assert!(t.remote.count() >= 1, "the conversation's own model answered");
    assert!(!t.remote.bodies().join("\n").contains("zebrahollow"));
    // With the local model only, it is recalled and goes to the local provider.
    let with = |f: &Fake| f.bodies().iter().filter(|b| b.contains("zebrahollow")).count();
    t.turn(None, None).await;
    assert_eq!(with(&t.local), 1);
    // In acme's own turn it is recalled too.
    t.turn(Some(&t.acme), None).await;
    assert_eq!(with(&t.local), 2);
    assert!(!t.remote.bodies().join("\n").contains("zebrahollow"), "the remote fake never got it");
}
