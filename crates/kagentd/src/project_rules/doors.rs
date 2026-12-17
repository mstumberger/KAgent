//! The rig of the side-door tests (routes.md section 12.11): project acme under a rule, project beta without one, the daemon's
//! shared decision installed, real turns built by `TurnConfig` and answered by fake providers on loopback that call one tool and
//! record every request body. `custom` (LOCAL) is at loopback, `custom-2` (REMOTE) at a name that needs a lookup.

use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::content_rule::{ContentRules, TurnScope};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, Via};
use kagent_core::session::SessionStore;
use kagent_core::skills::{SkillRoot, SkillSource};
use kagent_core::tool::{Tool, ToolContext, ToolRegistry};
use kagent_providers::ProviderStore;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::fake::{http_for, Fake};
use crate::memory::{MemoryHub, MemoryStore, ProviderGate};
use crate::settings::Settings;
use crate::skills::SkillHub;

pub const LOCAL: &str = "custom::m";
pub const REMOTE: &str = "custom-2::m";

pub struct Doors {
    pub dir: tempfile::TempDir,
    /// The folders, canonical: acme has the rule, beta none.
    pub acme: String,
    pub beta: String,
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
    pub rules: Arc<ContentRules>,
    pub _memory: Arc<MemoryHub>,
    pub skills: Arc<SkillHub>,
    pub tickets: Arc<crate::tickets::Tickets>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub _engine: Arc<kagent_core::workflow::Engine>,
    pub agent: Arc<Agent>,
    pub local: Fake,
    pub remote: Fake,
    call: Arc<Mutex<(String, Value)>>,
}

fn folder(dir: &std::path::Path, name: &str) -> String {
    std::fs::create_dir_all(dir.join(name)).unwrap();
    std::fs::canonicalize(dir.join(name)).unwrap().display().to_string()
}

/// The rig with acme under `rule`. The tools the agent has: `sessions`, the memory tools with `session_search`, `load_skill`,
/// `skill_save`, `skill_delete` and `tickets`, each as the daemon wires it.
pub async fn doors(rule: Value) -> Doors {
    let dir = tempfile::tempdir().unwrap();
    let (acme, beta) = (folder(dir.path(), "acme"), folder(dir.path(), "beta"));
    let call: Arc<Mutex<(String, Value)>> = Arc::new(Mutex::new(("sessions".into(), json!({"action": "list"}))));
    let (local, remote) = (Fake::calling(call.clone()).await, Fake::calling(call.clone()).await);
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    for (name, base) in [("L", local.local()), ("R", remote.remote())] {
        let p = providers.add_from_template("custom", Some(name.into()), Some(base), Some("k-0001-secret".into()), Default::default(), None).unwrap();
        providers.update(&p.id, |p| p.models = vec![super::tests::row("m")]).unwrap();
    }
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    {
        let mut s = settings.write().unwrap();
        s.patch(json!({"projectRules": {"rules": {&acme: rule}}})).unwrap();
        s.chat_model = LOCAL.into();
        s.fallback_model = String::new();
        s.fast_model = String::new();
    }
    super::install(&providers, settings.clone());
    let rules = Arc::new(ContentRules::default());
    rules.set_gate(Arc::new(ProviderGate(providers.clone())));
    let (events, _) = broadcast::channel(256);
    let sessions = dir.path().join("sessions");
    let memory = Arc::new(MemoryHub::new(MemoryStore::new(dir.path().join("memory")), sessions.clone(), Arc::new(OnceLock::from(settings.clone())), events.clone()).with_content_rules(rules.clone()));
    let roots = [SkillRoot { path: dir.path().join("skills"), source: SkillSource::User }];
    std::fs::create_dir_all(&roots[0].path).unwrap();
    let projects = Arc::new(kagent_core::skills::SkillProjects::at(dir.path().join("skill-projects.json")));
    let skills = Arc::new(SkillHub::new(&roots, &[], events.clone(), dir.path().join("skill-usage.json")).with_guard(rules.clone(), projects));
    let tickets = crate::tickets::Tickets::new(dir.path().join("tickets"), events.clone());
    let cell: crate::tickets::tool::TicketsCell = Arc::new(OnceLock::from(tickets.clone()));
    let mut tools: Vec<Arc<dyn Tool>> = vec![Arc::new(kagent_core::tools::sessions::Sessions::new(sessions.clone()).unwrap().with_rules(rules.clone()))];
    tools.extend(memory.tools());
    tools.push(Arc::new(skills.tool()));
    tools.extend(skills.author_tools());
    tools.push(Arc::new(crate::tickets::tool::TicketsTool::new(cell).with_rules(rules.clone())));
    let waccess = kagent_core::tools::workflow::WorkflowAccess::default();
    tools.push(Arc::new(kagent_core::tools::workflow::WorkflowStatus::new(waccess.clone())));
    let mut registry = ToolRegistry::new();
    for tool in &tools {
        registry.register(tool.clone());
    }
    let turn_config = crate::turn_config::TurnConfig {
        settings: settings.clone(),
        providers: providers.clone(),
        machine: crate::machine::MachineSnapshot::with(Arc::new(|| Box::pin(async { json!({}) })), crate::machine::MAX_AGE).await,
        skills: skills.clone(),
        memory: memory.clone(),
        tool_index: tools.iter().map(|t| (t.contract().name.clone(), kagent_core::tools::group_of(&t.contract().name))).collect(),
        code_graph: None,
    };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(kagent_providers::ProvidersClient::new(providers.clone()).with_http(http_for(remote.port))),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(&sessions).unwrap(),
        events,
        config: Arc::new(move |turn| turn_config.build(turn)),
        on_rules_changed: None,
    });
    tickets.attach(&agent);
    agent.set_recall(Arc::new(crate::memory::HubRecall(memory.clone())));
    // Runs on disk before the engine reads them: the run of acme is in `doors_runs.rs`.
    let engine = super::doors_runs::engine(&agent, dir.path(), &acme, &beta, &rules);
    waccess.attach(&engine);
    Doors { dir, acme, beta, settings, providers, rules, _memory: memory, skills, tickets, tools, _engine: engine, agent, local, remote, call }
}

impl Doors {
    /// A conversation of `project` with this title and this text, as the owner had it.
    pub async fn conversation(&self, project: Option<&str>, title: &str, said: &str) -> String {
        let store = self.agent.store();
        let id = store.create(title).await.unwrap().id;
        store.append(&id, &[Message::user(said), Message::assistant(format!("noted: {said}"), vec![])]).await.unwrap();
        self.agent.set_project(&id, project.map(String::from)).await.unwrap();
        id
    }

    /// One turn of a new conversation of `project` answered by `chat`, whose model calls `tool` with `input` once. Its session id.
    pub async fn turn(&self, project: Option<&str>, chat: &str, tool: &str, input: Value) -> String {
        *self.call.lock().unwrap() = (tool.to_string(), input);
        self.settings.write().unwrap().chat_model = chat.to_string();
        let id = self.agent.store().create("asking").await.unwrap().id;
        self.agent.set_project(&id, project.map(String::from)).await.unwrap();
        self.agent.send(&id, "look it up".into(), Via::Text).await.unwrap();
        self.agent.wait_idle(&id).await;
        id
    }

    /// Every body `fake` received, as one text.
    pub fn sent(fake: &Fake) -> String {
        fake.bodies().join("\n")
    }

    /// The tool result the model got in the last request `fake` received after a call: the content of the tool message.
    pub fn told(fake: &Fake) -> String {
        let bodies = fake.bodies();
        let last = bodies.iter().rev().find(|b| b.contains("\"role\":\"tool\"")).cloned().unwrap_or_default();
        let Some(at) = last.rfind("\"role\":\"tool\"") else { return String::new() };
        let start = last[..at].rfind("{\"content\"").unwrap_or(0);
        last[start..at].to_string()
    }

    /// A call of tool `name` in the session `session` straight to the tool, with `scope` recorded for it first (none: no scope).
    pub async fn call(&self, name: &str, session: &str, scope: Option<TurnScope>, input: Value) -> (bool, String) {
        if let Some(scope) = scope {
            self.rules.set_scope(session, scope);
        }
        let tool = self.tools.iter().find(|t| t.contract().name == name).unwrap().clone();
        let mut ctx = ToolContext::standalone(Duration::from_secs(5), 200_000);
        ctx.session_id = session.into();
        let out = tool.call(input, ctx).await.unwrap();
        (out.is_error, out.content)
    }

    /// A skill of the owner's root with this body, written in the turn of `project` (its record), as `skill_save` leaves it.
    pub fn skill(&self, name: &str, body: &str, project: Option<&str>) {
        let dir = self.dir.path().join("skills").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name} steps\n---\n{body}\n")).unwrap();
        kagent_core::skills::SkillProjects::at(self.dir.path().join("skill-projects.json")).set(name, project).unwrap();
        self.skills.reload();
    }

    /// Rules that cannot be read from now on.
    pub fn break_rules(&self) {
        self.providers.set_rule_source(Arc::new(|_| Err("the settings file is broken".into())));
    }
}

/// A scope of `project` whose models are `refs`.
pub fn scope(project: Option<&str>, refs: &[&str]) -> TurnScope {
    TurnScope { project: project.map(String::from), refs: refs.iter().map(|r| r.to_string()).collect() }
}
