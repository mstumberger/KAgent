//! Researches of the daemon on the loopback fake: a SearXNG answer, its pages, a scripted model, real sessions and the real tool path.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use axum::http::StatusCode;
use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::{AgentConfig, AgentDeps};
use kagent_core::model::{ModelDelta, ModelRequest, ModelResponse, CALL_PROJECT};
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, ToolCall, Usage, Via};
use kagent_core::research::Step;
use kagent_core::session::SessionStore;
use kagent_core::tool::{Tool, ToolContext, ToolRegistry};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use tokio_util::sync::CancellationToken;

use super::store::By;
use super::*;
use crate::web::fake::{Fake, MemoryKeys, Reply, ALIAS};
use crate::web::Engines;

mod gated;
mod jobs;
mod tool;

const FACT: &str = "The old bridge was opened in 1932.";

/// The four steps of a research, and a chat turn that calls the tool `research` once.
#[derive(Default)]
struct Model {
    asked: Mutex<Vec<(String, Option<String>)>>,
    /// Held: requests that read a page wait for `go`.
    held: AtomicBool,
    go: Notify,
    /// A chat turn waits here, when set.
    chat_held: AtomicBool,
    chat_go: Notify,
    breaks: AtomicBool,
}

#[async_trait]
impl ModelClient for Model {
    async fn complete(&self, r: ModelRequest, _: mpsc::UnboundedSender<ModelDelta>, _: CancellationToken) -> anyhow::Result<ModelResponse> {
        let step = [("You plan", "plan"), ("You read", "read"), ("You check", "gaps"), ("You write", "write")].iter().find(|(s, _)| r.system.starts_with(s)).map_or("chat", |(_, n)| n);
        let project = CALL_PROJECT.try_with(Clone::clone).ok().flatten();
        self.asked.lock().unwrap().push((step.into(), project));
        let usage = Usage { input_tokens: 1_000, ..Default::default() };
        let text = match step {
            "plan" => json!({"subQuestions": [{"question": "When?", "queries": ["bridge opened"]}]}).to_string(),
            "read" => {
                assert!(!self.breaks.load(Ordering::SeqCst), "a fault inside the research");
                if self.held.load(Ordering::SeqCst) {
                    self.go.notified().await;
                }
                json!({"claims": [{"subQuestion": 1, "claim": "It opened in 1932.", "quote": FACT}]}).to_string()
            }
            "gaps" => json!({"queries": []}).to_string(),
            "write" => json!({"answer": [{"text": "It opened in 1932.", "claims": [1]}], "findings": []}).to_string(),
            _ => {
                if self.chat_held.load(Ordering::SeqCst) {
                    self.chat_go.notified().await;
                }
                if r.messages.last().is_some_and(|m| m.content == "research it") {
                    let call = ToolCall { id: "c1".into(), name: "research".into(), input: json!({"question": "How old is the bridge?"}) };
                    return Ok(ModelResponse { tool_calls: vec![call], usage, ..Default::default() });
                }
                "fine".into()
            }
        };
        Ok(ModelResponse { text, usage, ..Default::default() })
    }
}

/// 0.01 a request; the price is unknown when `unseen`.
#[derive(Default)]
struct Till {
    unseen: AtomicBool,
}

impl Spend for Till {
    fn caps(&self) -> Caps {
        Caps { currency: "USD".into(), ask_per_request: None, per_conversation_per_day: None, per_day: None }
    }
    fn price(&self, _: &str) -> Priced {
        if self.unseen.load(Ordering::SeqCst) { Priced::Unseen("no price".into()) } else { Priced::Input(1_000_000) }
    }
    fn spent(&self, _: &str) -> Spent {
        Spent::default()
    }
    fn answered(&self, _: &str, _: &str, _: &Usage) -> Charge {
        Charge { micro: Some(10_000), currency: "USD".into(), estimated: true }
    }
}

struct Rig {
    research: Arc<Research>,
    agent: Arc<Agent>,
    model: Arc<Model>,
    till: Arc<Till>,
    fake: Fake,
    session: String,
    tool: Arc<dyn Tool>,
    dir: tempfile::TempDir,
}

fn page(text: &str) -> Reply {
    Reply::ok("text/html; charset=utf-8", format!("<html><head><title>Bridge</title></head><body><p>{text}</p><p>{}</p></body></html>", "Other words about it. ".repeat(20)).as_bytes())
}

async fn rig() -> Rig {
    rig_in(tempfile::tempdir().unwrap(), PermissionMode::Full).await
}

async fn rig_in(dir: tempfile::TempDir, mode: PermissionMode) -> Rig {
    // The fake's own address stands in its answer, so the search answer is made by a second one.
    let pages = Fake::start(&[
        ("/a", page(FACT)),
        ("/b", page(FACT)),
        ("/moved", Reply::redirect(302, "/b")),
        ("/inside", Reply::redirect(302, "http://127.0.0.1:9/secret")),
        ("/results", Reply::json(200, &json!({"results": []}))),
    ])
    .await;
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let provider = providers.add_from_template("custom", Some("P".into()), Some("https://models.example/v1".into()), Some("k-test".into()), Default::default(), None).unwrap();
    providers.update(&provider.id, |p| p.models = vec![crate::project_rules::tests::row("m")]).unwrap();
    crate::project_rules::install(&providers, settings.clone());
    let cell: crate::web::SettingsCell = Arc::new(OnceLock::new());
    let _ = cell.set(settings.clone());
    let web = Arc::new(crate::web::Web::with(cell, Arc::new(MemoryKeys::default()), pages.egress(), Engines::default()));
    // The two pages, under two names of the one fake.
    let hits = json!({"results": [{"title": "A", "url": pages.url("/a"), "content": ""}, {"title": "B", "url": format!("http://{ALIAS}:{}/moved", pages.addr.port()), "content": ""}, {"title": "C", "url": pages.url("/inside"), "content": ""}]});
    let engine = Fake::start(&[("/search", Reply::json(200, &hits))]).await;
    {
        let mut s = settings.write().unwrap();
        s.patch(json!({"search": {"engines": ["searxng"], "searxUrl": engine.url("/")}})).unwrap();
        s.chat_model = format!("{}::m", provider.id);
    }
    let (model, till) = (Arc::new(Model::default()), Arc::new(Till::default()));
    let research_cell: ResearchCell = Default::default();
    let tool: Arc<dyn Tool> = Arc::new(super::tool::ResearchTool::new(research_cell.clone()));
    let mut registry = ToolRegistry::new();
    registry.register(tool.clone());
    let (events, _) = broadcast::channel(256);
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: "You are KAgent".into(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(20)),
        store,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_project_rules(Arc::new(crate::project_rules::Policy { settings: settings.clone(), providers: providers.clone() }));
    let research = Research::new(Deps {
        agent: agent.clone(),
        web,
        providers,
        settings,
        model: model.clone(),
        spend: till.clone(),
        redact: Arc::new(|t| t.replace("sk-secret", "[removed]")),
        events,
        root: dir.path().join(FOLDER),
    });
    let _ = research_cell.set(research.clone());
    Rig { research, agent, model, till, fake: pages, session, tool, dir }
}

impl Rig {
    async fn post(&self, body: Value) -> Result<Record, crate::server::HttpError> {
        api::ask(&self.research, &self.session, &body).await
    }

    async fn begin(&self) -> Record {
        self.post(json!({"question": "How old is the bridge?"})).await.unwrap_or_else(|e| panic!("{}", e.2))
    }

    /// The job when `done` holds for it.
    async fn when(&self, id: &str, done: impl Fn(&Record) -> bool) -> Record {
        for _ in 0..1_000 {
            if let Some(r) = self.research.get(&self.session, id).filter(|r| done(r)) {
                return r;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("still waiting: {:?}", self.research.get(&self.session, id));
    }

    async fn reports(&self) -> Vec<Message> {
        self.agent.messages(&self.session).await.unwrap().into_iter().filter(|m| m.content.contains("The report of the research")).collect()
    }

    fn asked(&self, step: &str) -> usize {
        self.model.asked.lock().unwrap().iter().filter(|(s, _)| s == step).count()
    }

    fn set(&self, patch: Value) {
        self.research.deps.settings.write().unwrap().patch(patch).unwrap();
    }
}
