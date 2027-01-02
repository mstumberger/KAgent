//! routes.md section 12 in the daemon: the section and its canonical folders, and the paths of a conversation against fake providers
//! that record every request: the refused provider records nothing.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use kagent_core::agent::children::{ChildRequest, Profile};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::CALL_PROJECT;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_providers::config::ModelConfigPatch;
use kagent_providers::ProviderStore;
use serde_json::json;
use tokio::sync::broadcast;

use super::fake::{http_for, Fake};
use super::*;
use crate::memory::Embedder;

pub(crate) fn row(id: &str) -> kagent_providers::config::ModelEntry {
    kagent_providers::config::ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }
}

#[test]
fn a_rules_folder_is_saved_canonical_a_missing_one_is_refused_and_null_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let acme = dir.path().join("acme");
    std::fs::create_dir_all(acme.join("src")).unwrap();
    std::os::unix::fs::symlink(&acme, dir.path().join("link")).unwrap();
    let canonical = std::fs::canonicalize(&acme).unwrap().display().to_string();
    let mut s = Settings::defaults();
    s.patch(json!({"projectRules": {"rules": {format!("{}/link", dir.path().display()): {"mode": "localOnly"}}}})).unwrap();
    s.patch(json!({"projectRules": {"rules": {format!("{canonical}/src/..//src"): {"mode": "allow", "providers": ["ollama", "gemini#work"]}}}})).unwrap();
    let rules = rules_of(&s).unwrap();
    assert_eq!(rules.keys().cloned().collect::<Vec<_>>(), [canonical.clone(), format!("{canonical}/src")]);
    let e = s.patch(json!({"projectRules": {"rules": {"/no/such/folder": {"mode": "localOnly"}}}})).unwrap_err();
    assert!(e.contains("'/no/such/folder' is not a folder"), "{e}");
    s.patch(json!({"projectRules": {"rules": {&canonical: null}}})).unwrap();
    assert_eq!(rules_of(&s).unwrap().len(), 1);
    for (bad, said) in [
        (json!({"mode": "everything"}), "unknown variant"),
        (json!({"mode": "allow", "providers": ["a::b"]}), "is not a provider id"),
        (json!({"mode": "allow", "providers": ["a#bad name"]}), "is not a provider id"),
        (json!({"mode": "localOnly", "coders": [{"profile": "claude-edit", "sendsTo": " "}]}), "say where it sends this project"),
        (json!({"mode": "localOnly", "coders": [{"profile": "c", "sendsTo": "x"}, {"profile": "c", "sendsTo": "y"}]}), "is there twice"),
        (json!({"mode": "localOnly", "extra": 1}), "unknown field"),
    ] {
        let e = s.patch(json!({"projectRules": {"rules": {&canonical: bad.clone()}}})).unwrap_err();
        assert!(e.contains(said), "{bad}: {e}");
    }
}

pub(crate) struct Rig {
    pub _dir: tempfile::TempDir,
    pub project: String,
    pub agent: Arc<Agent>,
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
    /// `custom` at loopback (local), `custom-2` at `remote.test` (not local), each with model `m`.
    pub local: Fake,
    pub remote: Fake,
    /// Where the agent sends its events: a test subscribes here.
    pub events: broadcast::Sender<kagent_core::protocol::AgentEvent>,
}

/// An agent whose chat model is `chat`, with the provider client over the two fakes, and the rule `rule` on the project folder.
pub(crate) async fn rig(chat: &str, rule: serde_json::Value) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("acme");
    std::fs::create_dir_all(&project).unwrap();
    let project = std::fs::canonicalize(&project).unwrap().display().to_string();
    let (local, remote) = (Fake::start("from local").await, Fake::start("from remote").await);
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    for (name, base) in [("L", local.local()), ("R", remote.remote())] {
        let p = providers.add_from_template("custom", Some(name.into()), Some(base), Some("k-0001-secret".into()), Default::default(), None).unwrap();
        providers.update(&p.id, |p| p.models = vec![row("m")]).unwrap();
    }
    let mut s = Settings::defaults();
    s.chat_model = chat.into();
    if !rule.is_null() {
        s.patch(json!({"projectRules": {"rules": {&project: rule}}})).unwrap();
    }
    let settings = Arc::new(RwLock::new(s));
    install(&providers, settings.clone());
    let (events, _) = broadcast::channel(256);
    let agent = agent_sending(dir.path(), chat, &providers, &settings, http_for(remote.port), events.clone());
    Rig { _dir: dir, project, agent, settings, providers, local, remote, events }
}

/// An agent over the provider client of `providers` (with `http`), chat model `chat`, the rules of `settings` installed.
pub(crate) fn agent_over(dir: &std::path::Path, chat: &str, providers: &Arc<ProviderStore>, settings: &Arc<RwLock<Settings>>, http: reqwest::Client) -> Arc<Agent> {
    agent_sending(dir, chat, providers, settings, http, broadcast::channel(256).0)
}

fn agent_sending(dir: &std::path::Path, chat: &str, providers: &Arc<ProviderStore>, settings: &Arc<RwLock<Settings>>, http: reqwest::Client, events: broadcast::Sender<kagent_core::protocol::AgentEvent>) -> Arc<Agent> {
    let cfg = AgentConfig { model_ref: chat.into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(kagent_providers::ProvidersClient::new(providers.clone()).with_http(http)),
        tools: Arc::new(kagent_core::tool::ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(dir.join("sessions")).unwrap(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_project_rules(Arc::new(Policy { settings: settings.clone(), providers: providers.clone() }));
    agent
}

impl Rig {
    pub async fn session(&self, project: Option<&str>) -> String {
        let meta = self.agent.store().create("t").await.unwrap();
        self.agent.set_project(&meta.id, project.map(str::to_string)).await.unwrap();
        meta.id
    }

    pub async fn turn(&self, session: &str, text: &str) -> kagent_core::agent::TurnResult {
        self.agent.send(session, text.into(), Via::Text).await.unwrap();
        self.agent.wait_idle(session).await
    }
}

fn refused(result: &kagent_core::agent::TurnResult) -> String {
    assert_eq!(result.status, TurnStatus::Failed, "{result:?}");
    result.error.clone().unwrap_or_default()
}

#[tokio::test]
async fn a_turn_of_a_local_only_project_never_reaches_the_remote_provider_and_one_without_a_project_does() {
    let r = rig("custom-2::m", json!({"mode": "localOnly"})).await;
    let inside = r.session(Some(&format!("{}/src/..", r.project))).await;
    let e = refused(&r.turn(&inside, "the secret plan of acme").await);
    assert!(e.starts_with("not sent: project acme allows only local providers; m is at R (http://remote.test:"), "{e}");
    assert!(!e.contains("k-0001-secret"), "{e}");
    assert_eq!(r.remote.count(), 0, "the refused provider got no connection at all");
    // A conversation with no project is not restricted.
    let outside = r.session(None).await;
    assert_eq!(r.turn(&outside, "hello outside").await.text, "from remote");
    assert_eq!(r.remote.count(), 1);
    assert!(r.remote.bodies()[0].contains("hello outside") && !r.remote.bodies().iter().any(|b| b.contains("secret plan")));
    // Moved into the project, the next request is under its rule; what was sent stays sent.
    r.agent.set_project(&outside, Some(r.project.clone())).await.unwrap();
    assert!(refused(&r.turn(&outside, "now acme code").await).starts_with("not sent: project acme"));
    assert_eq!(r.remote.count(), 1);
    assert!(!r.remote.bodies().iter().any(|b| b.contains("acme code")));
}

#[tokio::test]
async fn a_local_model_answers_under_local_only_and_any_changes_nothing() {
    let r = rig("custom::m", json!({"mode": "localOnly"})).await;
    let s = r.session(Some(&r.project)).await;
    assert_eq!(r.turn(&s, "hello").await.text, "from local");
    assert_eq!((r.local.count(), r.remote.count()), (1, 0));
    let r = rig("custom-2::m", json!({"mode": "any"})).await;
    let s = r.session(Some(&r.project)).await;
    assert_eq!(r.turn(&s, "hello").await.text, "from remote");
    assert_eq!(r.remote.count(), 1);
}

#[tokio::test]
async fn an_allow_list_names_the_provider_that_may_receive_the_project() {
    let r = rig("custom::m", json!({"mode": "allow", "providers": ["custom-2"]})).await;
    let s = r.session(Some(&r.project)).await;
    let e = refused(&r.turn(&s, "hello").await);
    assert!(e.starts_with("not sent: project acme allows only R; m is at L (http://127.0.0.1:"), "{e}");
    assert_eq!(r.local.count(), 0);
}

#[tokio::test]
async fn a_subagent_a_compaction_and_a_memory_embedding_of_the_project_never_reach_the_remote_provider() {
    let r = rig("custom-2::m", json!({"mode": "localOnly"})).await;
    // Stored history first, before the session is loaded.
    let mut meta = r.agent.store().create("t").await.unwrap();
    let msgs: Vec<Message> = (0..3).flat_map(|i| [Message::user(format!("acme detail {i}")), Message::assistant(format!("noted {i}"), vec![])]).collect();
    r.agent.store().append(&meta.id, &msgs).await.unwrap();
    meta.message_count = msgs.len();
    meta.project = Some(r.project.clone());
    r.agent.store().save_meta(&meta).await.unwrap();
    let parent = meta.id.clone();
    // The subagent: refused when it starts, or when it asks (either way, nothing is sent).
    let req = ChildRequest { parent: parent.clone(), description: "look".into(), prompt: "look at acme".into(), profile: Profile::general(), model: None, worker: false, no_digest: false, strong: None };
    match r.agent.start_child(req).await {
        Err(e) => assert!(format!("{e:#}").contains("not sent: project acme"), "{e:#}"),
        Ok(view) => {
            let end = r.agent.wait_idle(&view.id).await;
            assert!(refused(&end).starts_with("not sent: project acme"));
        }
    }
    // A compaction by hand, outside any turn.
    let e = r.agent.compact(&parent).await.unwrap_err();
    assert!(format!("{e:?}").contains("not sent: project acme"), "{e:?}");
    // The embedding of a memory search made inside the project's turn.
    let embedder = crate::memory::ProviderEmbedder::new(r.providers.clone());
    let e = CALL_PROJECT.scope(Some(r.project.clone()), embedder.embed("custom-2::m", &["acme query".into()])).await.unwrap_err();
    assert!(e.to_string().starts_with("not sent: project acme"), "{e}");
    assert_eq!(r.remote.count(), 0, "nothing of the project reached the remote provider");
}

#[tokio::test]
async fn the_policy_answers_for_the_chat_model_a_route_and_a_coder() {
    use kagent_core::agent::project_rules::ProjectRules;
    let r = rig("custom-2::m", json!({"mode": "localOnly", "coders": [{"profile": "claude-edit", "sendsTo": "Anthropic, work"}]})).await;
    let p = Policy { settings: r.settings.clone(), providers: r.providers.clone() };
    assert!(p.model(&r.project, "").is_some_and(|w| w.starts_with("not sent: project acme")), "empty is the chat model");
    assert_eq!(p.model(&r.project, "custom::m"), None);
    assert_eq!(p.model("/elsewhere", "custom-2::m"), None);
    assert_eq!(p.coder(&r.project, "claude-edit"), None);
    let e = p.coder(&format!("{}/sub", r.project), "codex-edit").unwrap();
    assert_eq!(e, "not started: project acme allows only local providers; the coding agent codex-edit talks to its own provider and the rule does not allow it");
    assert_eq!(p.restricts(&r.project).as_deref(), Some("project acme allows only local providers"));
    assert_eq!(p.restricts("/elsewhere"), None);
}

#[tokio::test]
async fn the_page_view_says_what_is_local_what_is_allowed_what_is_refused_now_and_what_is_not_covered() {
    use kagent_core::agent::children::external::{CoderMode, CoderProfile, CoderTool};
    let r = rig("custom-2::m", json!({"mode": "localOnly", "coders": [{"profile": "claude-edit", "sendsTo": "Anthropic, work"}]})).await;
    let policy = Policy { settings: r.settings.clone(), providers: r.providers.clone() };
    let profile = |name: &str, tool| CoderProfile { name: name.into(), description: String::new(), tool, mode: CoderMode::Edit, model: String::new(), skip_permissions: false };
    let coders = [profile("claude-edit", CoderTool::Claude), profile("opencode-edit", CoderTool::Opencode)];
    let v = view::view(&policy, None, &coders, &r.project);
    assert_eq!(v["rule"]["mode"], "localOnly");
    assert_eq!(v["text"], "project acme allows only local providers");
    let rows: Vec<(String, bool, bool)> = v["providers"].as_array().unwrap().iter().filter(|p| p["id"].as_str().unwrap().starts_with("custom")).map(|p| (p["name"].as_str().unwrap().to_string(), p["local"].as_bool().unwrap(), p["allowed"].as_bool().unwrap())).collect();
    assert_eq!(rows, [("L".to_string(), true, true), ("R".to_string(), false, false)]);
    assert!(!v.to_string().contains("k-0001-secret"), "no key in the view");
    assert_eq!(v["coders"], json!([{"profile": "claude-edit", "tool": "claude", "allowed": true, "sendsTo": "Anthropic, work"}, {"profile": "opencode-edit", "tool": "opencode", "allowed": false, "sendsTo": ""}]));
    assert!(v["refusedNow"]["brain"].as_str().is_some_and(|b| b.starts_with("not sent: project acme allows only local providers; m is at R")));
    assert_eq!(v["notCovered"].as_array().unwrap().len(), view::NOT_COVERED.len());
    assert_eq!(v["follows"], view::FOLLOWS, "what follows the rule in other conversations (routes.md 12.11)");
    assert!(!v["notCovered"].to_string().contains("used in another conversation"));
    // A subfolder shows the rule it falls under, and has none of its own.
    let sub = format!("{}/src", r.project);
    std::fs::create_dir_all(&sub).unwrap();
    let v = view::view(&policy, None, &coders, &sub);
    assert_eq!((v["rule"].clone(), v["inherited"].as_str()), (serde_json::Value::Null, Some(r.project.as_str())));
    // Without a rule: nothing is refused.
    let v = view::view(&policy, None, &coders, "/elsewhere");
    assert!(v["text"].is_null() && v["refusedNow"]["brain"].is_null());
}
