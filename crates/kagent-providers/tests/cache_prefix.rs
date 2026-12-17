//! The guard of context.md section 6 (the silent regression the API's documentation warns about): a conversation of three owner
//! turns runs with a scripted model through the real loop; every request is rendered as the anthropic-messages body a provider
//! with `caching: anthropic` gets, the markers are stripped, and the tools, the system and the messages of each request up to its
//! last message must be a byte prefix of the next request's. The first turn hints the desktop group; the second hints nothing,
//! which used to drop that group again (the tool set changed, and with it every byte after it), and makes a tool call whose result
//! is appended; the third answers. The same conversation on a window under 32,000 tokens keeps the old behaviour and must break
//! the prefix, so the check is seen to fail when the set changes. Each turn recalls a different memory (memory.md section 2): a
//! stored note after the owner's message, so the system text stays the same.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::declare::Declare;
use kagent_core::agent::recalled::{Recall, RecalledMemory};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use kagent_providers::adapters::anthropic::{build_body, BodyParams};
use kagent_providers::adapters::anthropic_cache::{count_markers, strip_markers, MAX_MARKERS};
use kagent_providers::config::Caching;
use kagent_providers::rules::ModelConfig;

/// Answers from a script and keeps every request whole.
#[derive(Clone)]
struct Scripted {
    queue: Arc<Mutex<Vec<ModelResponse>>>,
    seen: Arc<Mutex<Vec<ModelRequest>>>,
}

#[async_trait]
impl ModelClient for Scripted {
    async fn complete(&self, request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, _cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.seen.lock().unwrap().push(request);
        Ok(self.queue.lock().unwrap().remove(0))
    }
}

/// A read-only tool that answers at once.
struct Probe(ToolContract);

#[async_trait]
impl Tool for Probe {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok("Filesystem 87% used"))
    }
}

/// The daemon's recall: a different memory for each owner message, every one allowed.
struct Memories(Mutex<Vec<RecalledMemory>>);

impl Recall for Memories {
    fn take(&self, _session_id: &str) -> Vec<RecalledMemory> {
        let mut left = self.0.lock().unwrap();
        if left.is_empty() { Vec::new() } else { vec![left.remove(0)] }
    }
    fn allowed(&self, _session_id: &str, _name: &str) -> bool {
        true
    }
}

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

/// Run the three turns on a model with this window; the requests the loop sent.
async fn conversation(window: usize) -> Vec<ModelRequest> {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, mut events) = broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    // `system_info` is core; `media` is of the desktop group ("pause the music" hints it); `disk_info` is never hinted here.
    for name in ["system_info", "media", "disk_info"] {
        tools.register(Arc::new(Probe(ToolContract::read_only(name, "probe", json!({"type": "object", "properties": {"path": {"type": "string"}}})))));
    }
    let access = kagent_core::tools::discover::SearchAccess::default();
    access.register(&mut tools);
    let script = vec![
        say("Paused."),
        ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: "system_info".into(), input: json!({}) }], ..Default::default() },
        say("The disk is 87% full."),
        say("You are welcome."),
    ];
    let model = Scripted { queue: Arc::new(Mutex::new(script)), seen: Arc::new(Mutex::new(Vec::new())) };
    let cfg = AgentConfig {
        model_ref: "anthropic::claude-x".into(),
        system_prompt: "You are KAgent. Working rules: measure, don't guess.\n".into(),
        session_prompt: "Today: Saturday 2026-12-12 (Europe/Ljubljana, UTC+01:00).\nSkills: none.\n".into(),
        max_iterations: 8,
        options: Default::default(),
        privilege: kagent_core::tool::PrivilegeMethod::None,
        context_tokens: window,
        fallback_model_ref: String::new(),
        fallback_context_tokens: 0,
        fallback_max_output: None,
    };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model.clone()),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    agent.set_declare_source(Arc::new(|| Declare::Core));
    agent.set_clock_notes(true);
    let memory = |name: &str, body: &str| RecalledMemory { name: name.into(), body: body.into() };
    agent.set_recall(Arc::new(Memories(Mutex::new(vec![memory("music", "The owner listens on Spotify."), memory("disk", "/home is on the NVMe disk."), memory("manners", "Short answers.")]))));
    for text in ["pause the music", "how full is the disk", "thanks"] {
        agent.send(&session, text.into(), Via::Text).await.unwrap();
        let done = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let AgentEvent::TurnFinished { status, .. } = events.recv().await.unwrap() {
                    return status;
                }
            }
        })
        .await
        .expect("the turn ends");
        assert_eq!(done, TurnStatus::Completed);
    }
    let seen = model.seen.lock().unwrap().clone();
    seen
}

/// The body a provider with `caching: anthropic` gets for this request.
fn body(r: &ModelRequest) -> Value {
    let (options, config) = (r.options.clone(), ModelConfig::default());
    build_body(&BodyParams { model_id: "claude-x", system: &r.system, messages: &r.messages, tools: &r.tools, options: &options, config: &config, caching: Caching::Anthropic, layout: r.layout, anthropic_api: true })
}

/// Whether `before`'s tools, system and messages are a byte prefix of `after`'s (markers stripped), up to `before`'s last message.
fn prefix_holds(before: &ModelRequest, after: &ModelRequest) -> Result<(), String> {
    let (mut a, mut b) = (body(before), body(after));
    strip_markers(&mut a);
    strip_markers(&mut b);
    let n = a["messages"].as_array().map_or(0, Vec::len);
    let head = |v: &Value| -> String {
        let msgs: Vec<Value> = v["messages"].as_array().map(|m| m.iter().take(n).cloned().collect()).unwrap_or_default();
        format!("{}{}{}", v["tools"], v["system"], Value::Array(msgs))
    };
    let (ha, hb) = (head(&a), head(&b));
    if ha == hb {
        Ok(())
    } else {
        let at = ha.bytes().zip(hb.bytes()).position(|(x, y)| x != y).unwrap_or(ha.len().min(hb.len()));
        Err(format!("the prefix breaks at byte {at}: ...{}... against ...{}...", &ha[at.saturating_sub(40)..(at + 40).min(ha.len())], &hb[at.saturating_sub(40)..(at + 40).min(hb.len())]))
    }
}

#[tokio::test]
async fn each_request_starts_with_the_whole_request_before_it() {
    let requests = conversation(131_072).await;
    assert_eq!(requests.len(), 4, "turn 1, turn 2 with its call and its answer, turn 3");
    for (i, pair) in requests.windows(2).enumerate() {
        if let Err(e) = prefix_holds(&pair[0], &pair[1]) {
            panic!("request {} is not a prefix of request {}: {e}", i + 1, i + 2);
        }
        assert!(pair[1].layout.previous_end.is_some(), "request {} knows where the one before it ended", i + 2);
    }
    for (i, r) in requests.iter().enumerate() {
        let b = body(r);
        let n = count_markers(&b);
        assert!((2..=MAX_MARKERS).contains(&n), "request {}: {n} markers", i + 1);
        assert!(!r.system.contains("Local time"), "no clock in the system text");
    }
    assert!(requests.iter().all(|r| r.system == requests[0].system), "a different memory each turn leaves the system text byte-identical");
    assert!(requests[3].messages.iter().any(|m| m.content.contains("- manners: Short answers.")), "the third turn's memory is in its note");
    let names: Vec<&str> = requests[1].tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, vec!["media", "system_info", "tool_search"], "the hinted tool stayed, ordered by name");
}

#[tokio::test]
async fn on_a_small_window_the_set_of_each_request_breaks_the_prefix_as_before() {
    // The old behaviour (kept for a window under 32,000): the guard must see the break, else it guards nothing.
    let requests = conversation(16_384).await;
    assert!(prefix_holds(&requests[0], &requests[1]).is_err(), "turn 2 hints nothing: the desktop tool left the set");
}
