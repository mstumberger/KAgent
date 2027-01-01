//! The owner's voice session `cf7e90a7` of 2026-12-06, scripted from the table of section 2 of the factory plan (not from his files):
//! "Add this to to-do list" made a ticket with no project and no done-when, the live model started a subagent itself, the owner said
//! "I said use Claude Code". Played again here it ends with exactly one ready ticket and no worker started by the live model.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::voice_work::HAND_OFF;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, ToolCall, ToolCallStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

use super::interview::{Interviews, Reply};
use crate::live::tool_call::live_refusal;
use crate::projects::Registry;
use crate::tickets::{By, Filter, Kind, Tickets};

struct NoModel;

#[async_trait]
impl ModelClient for NoModel {
    async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        anyhow::bail!("no model: the live model's calls are scripted")
    }
}

/// A worker that only counts that it was started.
struct Worker {
    contract: ToolContract,
    started: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for Worker {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.started.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("started"))
    }
}

struct Session {
    agent: Arc<Agent>,
    hub: Arc<Tickets>,
    id: String,
    started: Arc<AtomicUsize>,
    interviews: Interviews,
    _dir: tempfile::TempDir,
}

impl Session {
    async fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path().join("sessions")).unwrap();
        let id = store.create("Voice session").await.unwrap().id;
        let (events, _) = broadcast::channel(256);
        let started = Arc::new(AtomicUsize::new(0));
        let mut registry = ToolRegistry::new();
        for name in ["agent_run", "coder_run"] {
            registry.register(Arc::new(Worker { contract: ToolContract::read_only(name, "a worker", json!({"type": "object"})), started: started.clone() }));
        }
        let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
        let agent = Agent::new(AgentDeps {
            services: None,
            hooks: None,
            audit: None,
            model: Arc::new(NoModel),
            tools: Arc::new(registry),
            permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
            broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
            store,
            events: events.clone(),
            config: Arc::new(move |_| cfg.clone()),
            on_rules_changed: None,
        });
        let hub = Tickets::new(dir.path().join("tickets"), events);
        // The real way to the conversation: the agent's stored messages.
        hub.attach(&agent);
        let reg = Arc::new(Registry::open(&dir.path().join("config")));
        for (rel, name) in [("code/KAgent", "KAgent"), ("code/ZCode", "ZCode")] {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(&p).unwrap();
            reg.add(&std::fs::canonicalize(p).unwrap().to_string_lossy(), Some(name)).unwrap();
        }
        hub.attach_projects(reg);
        Self { agent, hub, id, started, interviews: Interviews::default(), _dir: dir }
    }

    /// A live turn ends: its transcript is stored, as `flush_transcripts` does.
    async fn turn(&self, owner: &str, assistant: &str) {
        let mut msgs = vec![Message::user(owner).with_via(Via::Voice)];
        if !assistant.is_empty() {
            msgs.push(Message::assistant(assistant, vec![]).with_via(Via::Voice));
        }
        self.agent.append_external(&self.id, msgs).await.unwrap();
    }

    /// A call of the live model as `live/tool_call.rs` makes it: the live path's refusal first, then the engine.
    async fn live_call(&self, name: &str, args: Value) -> (Option<&'static str>, ToolCallStatus, String) {
        let refused = live_refusal(&self.hub, name, &args);
        let call = ToolCall { id: format!("live-{name}"), name: name.into(), input: args };
        let (msg, status) = self.agent.execute_call(&self.id, "live", &call, &CancellationToken::new(), PrivilegeMethod::None).await;
        (refused, status, msg.content)
    }

    async fn hand_off(&self, words: &str) -> Reply {
        self.interviews.hand_off(&self.hub, &self.id, words, &String::new, &|t: &str| t.to_string(), Duration::from_millis(300)).await
    }
}

#[tokio::test]
async fn the_session_of_2026_12_06_ends_with_one_ready_ticket_and_no_worker() {
    let s = Session::open().await;
    // 1. "Add this to to-do list", said in two pieces with a pause, as speech-to-text gave it.
    s.turn("Add this to to-do list.", "").await;
    s.turn("You should know your own features and what is new.", "").await;
    // 2. The live model starts a subagent with its own brief and a local model: refused by the live path and by the engine.
    let (refused, status, text) = s.live_call("agent_run", json!({"task": "For Mark: list the features", "profile": "local"})).await;
    assert!(refused.is_some_and(|r| r.contains(HAND_OFF)) && status == ToolCallStatus::Denied && text.contains(HAND_OFF), "{text}");
    // ... and files the wish itself as a ticket with a project and done-when it made up: refused, it is work.
    let (refused, ..) = s.live_call("tickets", json!({"action": "add", "title": "Feature guide", "kind": "self", "project": "KAgent", "done_when": ["a list exists"]})).await;
    assert!(refused.is_some_and(|r| r.contains(HAND_OFF)));
    // 3. It hands the owner's words off: the first missing question comes back at once.
    let q = s.hand_off("Add this to to-do list. You should know your own features and what is new.").await;
    assert_eq!(q, Reply::Question { say: "Which project is it for: KAgent, ZCode, or this computer?".into() });
    s.agent.append_external(&s.id, vec![Message::assistant("Which project is it for: KAgent, ZCode, or this computer?", vec![]).with_via(Via::Voice)]).await.unwrap();
    // 4. "I said use Claude Code": the live model tries a coder run again. Refused; the question still waits.
    s.turn("I said use Claude Code.", "").await;
    let (refused, status, _) = s.live_call("coder_run", json!({"profile": "claude-edit", "task": "features"})).await;
    assert!(refused.is_some() && status == ToolCallStatus::Denied);
    // 5. The owner answers the question.
    s.turn("KAgent", "").await;
    assert_eq!(s.hand_off("KAgent").await, Reply::Question { say: "How will we know it worked?".into() });
    s.turn("When I ask what is new, you answer from a file, not from a web search.", "").await;
    let made = s.hand_off("when I ask what is new you answer from a file not from a web search").await;
    let Reply::Made { key, .. } = &made else { panic!("{made:?}") };

    let all = s.hub.list(&Filter::default()).tickets;
    assert_eq!(all.len(), 1, "exactly one ticket");
    let t = &all[0];
    assert_eq!(&t.key, key);
    assert!(t.ready && t.kind == Some(Kind::SelfWork) && t.project.as_deref().is_some_and(|p| p.ends_with("code/KAgent")), "{t:?}");
    assert_eq!(t.description, "Add this to to-do list. You should know your own features and what is new.", "the owner's two pieces, verbatim");
    assert_eq!(t.done_when, vec!["When I ask what is new, you answer from a file, not from a web search.".to_string()]);
    assert!(t.notes.iter().filter(|n| n.by == By::Owner).count() == 2);
    let context = t.context.as_ref().unwrap().text();
    assert!(context.contains("[owner, speech-to-text] I said use Claude Code.") && !context.contains("For Mark"), "{context}");
    assert!(!format!("{t:?}").contains("local"), "nothing of the live model's brief");
    assert_eq!(s.started.load(Ordering::SeqCst), 0, "no worker was started");
    assert!(s.agent.children_of(&s.id).is_empty());
}
