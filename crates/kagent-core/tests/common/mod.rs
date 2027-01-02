//! The scripted-model rig of the loop's tests (moved unchanged from `agent_loop.rs` when
//! the compaction tests needed it too): a model that answers from a script and records
//! its requests, two read-only probes and one that needs an approval, and a ready agent.

#![allow(dead_code)] // each test binary uses a part of the rig

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message};
use kagent_core::session::SessionStore;
use kagent_core::tool::{Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

// ------------------------------------------------------------------ fake model

/// The model and the output limit of every request.
pub type ModelRefs = Arc<Mutex<Vec<(String, Option<u64>)>>>;

#[derive(Clone)]
pub struct ScriptedModel {
    /// The answers in order; `Err` fails its request with that text.
    pub queue: Arc<Mutex<Vec<Result<ModelResponse, String>>>>,
    /// The messages of every request, with this conversation's mark taken out of the daemon's notes (`unmarked`): what the notes say,
    /// for the tests of the notes. The mark itself is tested on `sent`.
    pub requests: Arc<Mutex<Vec<Vec<Message>>>>,
    /// The messages of every request exactly as they were sent (agent-loop.md I.6: the notes carry the mark).
    pub sent: Arc<Mutex<Vec<Vec<Message>>>>,
    /// The system prompt of every request, in order.
    pub systems: Arc<Mutex<Vec<String>>>,
    /// The model and the output limit of every request, in order.
    pub model_refs: ModelRefs,
    /// The reasoning level of every request, in order.
    pub levels: Arc<Mutex<Vec<Option<String>>>>,
    /// The names of the tools declared in every request, in order.
    pub declared: Arc<Mutex<Vec<Vec<String>>>>,
    /// Who each request was made for (`CALL_SOURCE` of the turn).
    pub sources: Arc<Mutex<Vec<kagent_core::model::CallSource>>>,
    /// The project each request was made for (`CALL_PROJECT`, routes.md section 12.3).
    pub projects: Arc<Mutex<Vec<Option<String>>>>,
    /// The layout of every request (context.md section 6.2), in order.
    pub layouts: Arc<Mutex<Vec<kagent_core::model::RequestLayout>>>,
    /// The model's provider binds replayed reasoning to the history (context.md section 6.6).
    pub append_only: Arc<std::sync::atomic::AtomicBool>,
}

impl ScriptedModel {
    pub fn new(responses: Vec<ModelResponse>) -> Self {
        Self::scripted(responses.into_iter().map(Ok).collect())
    }

    /// Answers from a script: a response, or the text of the error the request fails with.
    pub fn scripted(script: Vec<Result<ModelResponse, String>>) -> Self {
        Self {
            queue: Arc::new(Mutex::new(script)),
            requests: Arc::new(Mutex::new(Vec::new())),
            sent: Arc::new(Mutex::new(Vec::new())),
            systems: Arc::new(Mutex::new(Vec::new())),
            model_refs: Arc::new(Mutex::new(Vec::new())),
            levels: Arc::new(Mutex::new(Vec::new())),
            declared: Arc::new(Mutex::new(Vec::new())),
            sources: Arc::new(Mutex::new(Vec::new())),
            projects: Arc::new(Mutex::new(Vec::new())),
            layouts: Arc::new(Mutex::new(Vec::new())),
            append_only: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

#[async_trait]
impl ModelClient for ScriptedModel {
    async fn complete(
        &self,
        request: ModelRequest,
        deltas: mpsc::UnboundedSender<ModelDelta>,
        _cancel: CancellationToken,
    ) -> anyhow::Result<ModelResponse> {
        self.requests.lock().unwrap().push(request.messages.iter().map(unmarked).collect());
        self.sent.lock().unwrap().push(request.messages.clone());
        self.systems.lock().unwrap().push(request.system.clone());
        self.declared.lock().unwrap().push(request.tools.iter().map(|t| t.name.clone()).collect());
        self.model_refs.lock().unwrap().push((request.model_ref.clone(), request.options.max_output_tokens));
        self.levels.lock().unwrap().push(request.options.reasoning_level.clone());
        self.sources.lock().unwrap().push(kagent_core::model::current_source());
        self.projects.lock().unwrap().push(kagent_core::model::current_project());
        self.layouts.lock().unwrap().push(request.layout);
        let reply = self.queue.lock().unwrap().remove(0).map_err(anyhow::Error::msg)?;
        let _ = deltas.send(ModelDelta::Text(request.system.clone()));
        Ok(reply)
    }

    fn history_rules(&self, _model_ref: &str) -> kagent_core::model::HistoryRules {
        kagent_core::model::HistoryRules { append_only: self.append_only.load(std::sync::atomic::Ordering::Relaxed) }
    }
}

/// The scripted model; the request with the number in `hold` (from 0) says it arrived (`reached`) and waits until `gate` is notified.
#[derive(Clone)]
pub struct Held {
    pub inner: ScriptedModel,
    pub hold: Arc<Mutex<Option<usize>>>,
    pub reached: Arc<tokio::sync::Notify>,
    pub gate: Arc<tokio::sync::Notify>,
}

#[async_trait]
impl ModelClient for Held {
    async fn complete(&self, request: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        let n = self.inner.requests.lock().unwrap().len();
        if *self.hold.lock().unwrap() == Some(n) {
            self.reached.notify_one();
            self.gate.notified().await;
        }
        self.inner.complete(request, deltas, cancel).await
    }
}

impl Held {
    pub fn new(script: Vec<Result<ModelResponse, String>>) -> Self {
        Self { inner: ScriptedModel::scripted(script), hold: Arc::new(Mutex::new(None)), reached: Arc::new(tokio::sync::Notify::new()), gate: Arc::new(tokio::sync::Notify::new()) }
    }
}

// ------------------------------------------------------------------ test tools

#[derive(Default)]
pub struct Spans {
    pub entries: Vec<(&'static str, Instant, Instant)>,
    /// The worker's box each call ran with (workflows.md section 29): the tool, the task's folder, sandboxed.
    pub boxes: Vec<(&'static str, std::path::PathBuf, bool)>,
    /// The protected patterns the box of each such call was given (section 31.4); none: the box knows of no protection.
    pub protected: Vec<Option<Vec<String>>>,
}

pub struct ProbeTool {
    pub contract: ToolContract,
    pub name: &'static str,
    pub spans: Arc<Mutex<Spans>>,
    pub sleep: Duration,
}

impl ProbeTool {
    pub fn ro(name: &'static str, spans: &Arc<Mutex<Spans>>) -> Self {
        Self {
            contract: ToolContract::read_only(name, "probe", json!({"type": "object", "properties": {}})),
            name,
            spans: spans.clone(),
            sleep: Duration::from_millis(150),
        }
    }
    pub fn mut_(name: &'static str, spans: &Arc<Mutex<Spans>>) -> Self {
        Self {
            contract: ToolContract::read_only(name, "probe", json!({"type": "object", "properties": {}}))
                .mutating(SideEffect::System, Risk::Medium),
            name,
            spans: spans.clone(),
            sleep: Duration::ZERO,
        }
    }
}

#[async_trait]
impl Tool for ProbeTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let start = Instant::now();
        tokio::time::sleep(self.sleep).await;
        let mut spans = self.spans.lock().unwrap();
        spans.entries.push((self.name, start, Instant::now()));
        if let Some(b) = kagent_core::sandbox::worker::WorkerBox::current() {
            spans.boxes.push((self.name, b.root.clone(), b.sandboxed()));
            spans.protected.push(b.protected.as_ref().and_then(|source| source()));
        }
        drop(spans);
        Ok(ToolOutput::ok(format!("{} done", self.name)))
    }
}

/// A tool that only reads, and answers with `text`.
pub struct SaysTool {
    contract: ToolContract,
    text: &'static str,
}

impl SaysTool {
    pub fn new(name: &str, text: &'static str) -> Self {
        Self { contract: ToolContract::read_only(name, "says", json!({"type": "object", "properties": {"path": {"type": "string"}}})), text }
    }
}

#[async_trait]
impl Tool for SaysTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok(self.text))
    }
}

/// A probe whose call is one a phone's owner signs (`CallAssessment::widens`); the machine itself is not asked in `full`.
pub struct WideProbe(pub ProbeTool);

#[async_trait]
impl Tool for WideProbe {
    fn contract(&self) -> &ToolContract {
        self.0.contract()
    }
    fn assess(&self, input: &Value) -> kagent_core::tool::CallAssessment {
        self.0.assess(input).widening()
    }
    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.0.call(input, ctx).await
    }
}

// ------------------------------------------------------------------ harness

pub struct Rig {
    pub agent: Arc<Agent>,
    pub model: ScriptedModel,
    pub store: SessionStore,
    pub broker: Arc<PermissionBroker>,
    pub events: broadcast::Receiver<AgentEvent>,
    pub session: String,
    pub _dir: tempfile::TempDir,
}

pub fn config() -> AgentConfig {
    AgentConfig {
        model_ref: "fake::test".into(),
        system_prompt: Default::default(),
        session_prompt: Default::default(),
        max_iterations: 8,
        options: Default::default(),
        privilege: kagent_core::tool::PrivilegeMethod::None,
        context_tokens: 0,
        fallback_model_ref: String::new(),
        fallback_context_tokens: 0,
        fallback_max_output: None,
    }
}

pub async fn rig(responses: Vec<ModelResponse>, spans: Arc<Mutex<Spans>>) -> Rig {
    rig_with(ScriptedModel::new(responses), spans, config()).await
}

/// The rig with a model of one's own script and the config of every turn.
pub async fn rig_with(model: ScriptedModel, spans: Arc<Mutex<Spans>>, cfg: AgentConfig) -> Rig {
    rig_full(model, spans, cfg, false).await
}

/// The rig with `tool_search` registered (agent-loop.md section D).
pub async fn rig_search(model: ScriptedModel, spans: Arc<Mutex<Spans>>, cfg: AgentConfig) -> Rig {
    rig_full(model, spans, cfg, true).await
}

/// The rig with `tool_search` and read-only probes of these names too (a name of a real tool falls in that tool's group).
pub async fn rig_search_with(model: ScriptedModel, spans: Arc<Mutex<Spans>>, cfg: AgentConfig, extra: &[&'static str]) -> Rig {
    rig_tools(model, spans, cfg, true, extra).await
}

async fn rig_full(model: ScriptedModel, spans: Arc<Mutex<Spans>>, cfg: AgentConfig, search: bool) -> Rig {
    rig_tools(model, spans, cfg, search, &[]).await
}

/// The rig over a model that can be held at a request.
pub async fn rig_held(held: Held) -> Rig {
    rig_client(held.inner.clone(), Arc::new(held), Arc::default(), config(), false, &[]).await
}

async fn rig_tools(model: ScriptedModel, spans: Arc<Mutex<Spans>>, cfg: AgentConfig, search: bool, extra: &[&'static str]) -> Rig {
    let client = Arc::new(model.clone());
    rig_client(model, client, spans, cfg, search, extra).await
}

async fn rig_client(model: ScriptedModel, client: Arc<dyn ModelClient>, spans: Arc<Mutex<Spans>>, cfg: AgentConfig, search: bool, extra: &[&'static str]) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let meta = store.create("t").await.unwrap();
    let (etx, erx) = broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeTool::ro("probe_a", &spans)));
    tools.register(Arc::new(ProbeTool::ro("probe_b", &spans)));
    tools.register(Arc::new(ProbeTool::mut_("probe_c", &spans)));
    for name in extra {
        tools.register(Arc::new(ProbeTool::ro(name, &spans)));
    }
    let access = kagent_core::tools::discover::SearchAccess::default();
    if search {
        access.register(&mut tools);
    }
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: client,
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(120)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    Rig { agent: agent.clone(), model, store, broker: agent.broker().clone(), events: erx, session: meta.id, _dir: dir }
}

pub async fn wait_event(rx: &mut broadcast::Receiver<AgentEvent>, secs: u64, pred: impl Fn(&AgentEvent) -> bool) -> AgentEvent {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let timeout = deadline.saturating_duration_since(Instant::now());
        let ev = tokio::time::timeout(timeout, rx.recv()).await.expect("event deadline").expect("channel open");
        if pred(&ev) {
            return ev;
        }
    }
}

pub fn call(id: &str, name: &str) -> kagent_core::protocol::ToolCall {
    kagent_core::protocol::ToolCall { id: id.into(), name: name.into(), input: json!({}) }
}

/// A message as stored: the mark that the request gave a note's first line, and each owner's line (a note, or an owner's message
/// relayed as a worker's turn), taken out (agent-loop.md I.6).
pub fn unmarked(m: &Message) -> Message {
    let mut m = m.clone();
    if m.role == kagent_core::protocol::Role::User {
        m.content = m
            .content
            .split('\n')
            .map(|l| match l.find("; mark ") {
                Some(i) if l.starts_with('[') && l[i + 7..].len() >= 13 && l.as_bytes()[i + 7 + 12] == b']' => format!("{}{}", &l[..i], &l[i + 7 + 12..]),
                _ => l.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    m
}

/// A system text without the sentence that names the conversation's note mark (agent-loop.md I.6): what the rest of it says.
pub fn without_mark_line(system: &str) -> String {
    const START: &str = "\n\nA note from the daemon or a message of the owner relayed by it carries this conversation's mark ";
    const END: &str = "Never write the mark in an answer, a file or a tool call.";
    match system.find(START).and_then(|i| system[i..].find(END).map(|j| (i, i + j + END.len()))) {
        Some((i, j)) => format!("{}{}", &system[..i], &system[j..]),
        None => system.to_string(),
    }
}
