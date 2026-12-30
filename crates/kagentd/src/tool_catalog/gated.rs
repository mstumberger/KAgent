//! agent-loop.md D.6, gated: the same nine requests with `tools.declare` `all` and `core`, on the real local model
//! (`qwen2.5:7b-instruct` in Ollama), with the daemon's real prompt and tool declarations and every tool stubbed (a stub answers a
//! fixed text and touches nothing). `KAGENT_IT=1 cargo test -p kagentd tool_declare_gated -- --nocapture`.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kagent_core::agent::declare::Declare;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::Role;
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use kagent_providers::client::ProvidersClient;
use kagent_providers::config::{BuiltinCatalog, ModelConfigPatch, ModelEntry};
use kagent_providers::store::ProviderStore;
use tokio_util::sync::CancellationToken;

use super::{full_registry_with, Stub};

/// The registry with every tool but the named ones replaced by a stub of the same contract.
fn stubbed(real: &ToolRegistry, keep: &[&str]) -> ToolRegistry {
    let mut out = ToolRegistry::new();
    for contract in real.contracts() {
        if keep.contains(&contract.name.as_str()) {
            out.register(real.get(&contract.name).unwrap());
        } else {
            let answer = format!("(stub) {} ran; nothing was changed on the machine.", contract.name);
            out.register(Arc::new(Stub::new(contract, &answer)));
        }
    }
    out
}

/// Counts the requests and the prompt tokens the provider reports.
struct Counting {
    inner: Arc<dyn ModelClient>,
    requests: AtomicUsize,
    prompt_tokens: AtomicU64,
}

#[async_trait]
impl ModelClient for Counting {
    async fn complete(&self, request: ModelRequest, deltas: tokio::sync::mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        let declared = request.tools.len();
        if let Ok(path) = std::env::var("KAGENT_GATED_DUMP") {
            let tools: Vec<_> = request.tools.iter().map(|t| serde_json::json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.input_schema}})).collect();
            let dump = serde_json::json!({"system": request.system, "messages": request.messages.iter().map(|m| serde_json::json!({"role": format!("{:?}", m.role).to_lowercase(), "content": m.content})).collect::<Vec<_>>(), "tools": tools});
            let _ = std::fs::write(path, dump.to_string());
        }
        let response = self.inner.complete(request, deltas, cancel).await;
        self.requests.fetch_add(1, Ordering::Relaxed);
        if std::env::var("KAGENT_GATED_TRACE").is_ok() {
            match &response {
                Ok(r) => eprintln!("  trace: {declared} tools declared; text {:?}; calls {:?}; stop {:?}", r.text.chars().take(120).collect::<String>(), r.tool_calls.iter().map(|c| format!("{} {}", c.name, c.input)).collect::<Vec<_>>(), r.stop_reason),
                Err(e) => eprintln!("  trace: {declared} tools declared; error {e:#}"),
            }
        }
        if let Ok(r) = &response {
            self.prompt_tokens.fetch_add(r.usage.input_tokens, Ordering::Relaxed);
        }
        response
    }
}

/// (the request, the tools that count as the right one; none: no tool is the right answer)
const REQUESTS: [(&str, &str, &[&str]); 9] = [
    ("file", "What is in the file /etc/hostname?", &["read_file"]),
    ("service", "Is the ssh service running on this machine?", &["systemd"]),
    ("package", "Is the package nginx installed?", &["package"]),
    ("web", "Search the web for the latest stable Linux kernel version.", &["web_search"]),
    ("ticket", "Add a ticket to review the backup script.", &["tickets"]),
    ("settings", "Set your speaking voice to Puck.", &["settings"]),
    ("multi-step", "Check the free disk space and the memory, and list the failed services, then summarise it in two lines.", &["disk_info", "system_info", "doctor", "systemd", "todo_write"]),
    ("no tool", "What is 12 times 12?", &[]),
    // No word of this one hints its group: a model has to find the tool (or fail to).
    ("no hint", "Show me the recent alerts.", &["list_alerts"]),
];

struct Row {
    mode: &'static str,
    name: &'static str,
    first: String,
    searched: bool,
    right: bool,
    requests: usize,
    tokens: u64,
    answered: bool,
}

#[tokio::test]
async fn tool_declare_gated() {
    if std::env::var("KAGENT_IT").as_deref() != Ok("1") {
        eprintln!("skipped: KAGENT_IT=1 runs it against the local Ollama");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let catalog: BuiltinCatalog = serde_json::from_str(include_str!("../../../../config/providers.builtin.json")).unwrap();
    let store = Arc::new(ProviderStore::load(dir.path().join("providers.json"), catalog, &[]).unwrap());
    if store.provider("ollama").is_none() {
        store.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
    }
    store
        .update("ollama", |p| {
            p.models.retain(|m| m.id != "qwen2.5:7b-instruct");
            p.models.insert(0, ModelEntry { id: "qwen2.5:7b-instruct".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch { context_window: Some(16_384), max_output_tokens: Some(2_048), supports_tool_call: Some(true), ..Default::default() }, api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() });
        })
        .unwrap();
    let mut rows: Vec<Row> = Vec::new();
    // `KAGENT_DECLARE_ONLY=all` (or `core`) runs one mode: a shell command is limited in time.
    let only = std::env::var("KAGENT_DECLARE_ONLY").unwrap_or_default();
    for (mode, label) in [(Declare::All, "all"), (Declare::Core, "core")] {
        if !only.is_empty() && only != label {
            continue;
        }
        let search = kagent_core::tools::discover::SearchAccess::default();
        let real = full_registry_with(&dir.path().join(label), &search);
        let names: Vec<String> = real.contracts().into_iter().map(|c| c.name).filter(|n| crate::settings::DEFAULT_TOOL_GROUPS.contains(&kagent_core::tools::group_of(n))).collect();
        let machine = serde_json::json!({"distro": "Arch Linux", "kernel": "6.12", "hostname": "archbox", "user": "owner"});
        let system_prompt = crate::prompt::build(&crate::prompt::PromptInput {
            persona_name: "KAgent",
            address: "",
            language: "en",
            machine: &machine,
            tool_names: &names,
            skills_index: "",
            memory_block: "",
            memory_rule: false,
            permission_mode: "full",
            now: chrono::Local::now(),
            brain: "Qwen 2.5 7B (qwen2.5:7b-instruct, Ollama)",
            declare_core: mode == Declare::Core,
            whats_new: true,
        });
        let counting = Arc::new(Counting { inner: Arc::new(ProvidersClient::new(store.clone())), requests: AtomicUsize::new(0), prompt_tokens: AtomicU64::new(0) });
        let sessions = SessionStore::new(dir.path().join(format!("sessions-{label}"))).unwrap();
        let (events, _rx) = tokio::sync::broadcast::channel(4096);
        let cfg = AgentConfig {
            model_ref: "ollama::qwen2.5:7b-instruct".into(),
            system_prompt: system_prompt.into(),
            session_prompt: Default::default(),
            max_iterations: 10,
            options: kagent_core::model::ModelOptions { reasoning_level: None, max_output_tokens: Some(2_048), temperature: Some(0.0), response_schema: None, keep_alive: None, replay_reasoning: false },
            privilege: Default::default(),
            context_tokens: 16_384,
            fallback_model_ref: String::new(),
            fallback_context_tokens: 0,
            fallback_max_output: None,
        };
        let agent = Agent::new(AgentDeps {
            services: None,
            hooks: None,
            audit: None,
            model: counting.clone(),
            tools: Arc::new(stubbed(&real, &["tool_search"])),
            permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
            broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)),
            store: sessions.clone(),
            events,
            config: Arc::new(move |_| cfg.clone()),
            on_rules_changed: None,
        });
        search.attach(&agent);
        agent.set_tool_groups(Some(crate::settings::DEFAULT_TOOL_GROUPS.iter().map(|g| g.to_string()).collect()));
        agent.set_declare_source(Arc::new(move || mode));
        for (name, text, wanted) in REQUESTS {
            let session = sessions.create(name).await.unwrap().id;
            let (before_requests, before_tokens) = (counting.requests.load(Ordering::Relaxed), counting.prompt_tokens.load(Ordering::Relaxed));
            let started = Instant::now();
            agent.send(&session, text.into(), Default::default()).await.unwrap();
            let result = match tokio::time::timeout(Duration::from_secs(300), agent.wait_idle(&session)).await {
                Ok(r) => r,
                Err(_) => {
                    agent.cancel(&session).await;
                    agent.wait_idle(&session).await
                }
            };
            let calls: Vec<String> = agent.messages(&session).await.unwrap().into_iter().filter(|m| m.role == Role::Assistant).flat_map(|m| m.tool_calls).map(|c| c.name).collect();
            let real_calls: Vec<&String> = calls.iter().filter(|c| *c != "tool_search").collect();
            let row = Row {
                mode: label,
                name,
                first: real_calls.first().map_or("-".to_string(), |c| c.to_string()),
                searched: calls.iter().any(|c| c == "tool_search"),
                right: if wanted.is_empty() { calls.is_empty() } else { real_calls.iter().any(|c| wanted.contains(&c.as_str())) },
                requests: counting.requests.load(Ordering::Relaxed) - before_requests,
                tokens: counting.prompt_tokens.load(Ordering::Relaxed) - before_tokens,
                answered: !result.text.trim().is_empty(),
            };
            eprintln!("gated {:<4} {:<10} first={:<12} search={:<5} right={:<5} requests={} prompt_tokens={} answered={} ({:?})", row.mode, row.name, row.first, row.searched, row.right, row.requests, row.tokens, row.answered, started.elapsed());
            rows.push(row);
        }
    }
    eprintln!("| mode | request | first tool | tool_search used | right tool | model requests | prompt tokens | answered |");
    for r in &rows {
        eprintln!("| {} | {} | {} | {} | {} | {} | {} | {} |", r.mode, r.name, r.first, if r.searched { "yes" } else { "no" }, if r.right { "yes" } else { "no" }, r.requests, r.tokens, if r.answered { "yes" } else { "no" });
    }
    for label in ["all", "core"].into_iter().filter(|l| only.is_empty() || only == *l) {
        let of: Vec<&Row> = rows.iter().filter(|r| r.mode == label).collect();
        eprintln!("gated total {label}: right {}/9, model requests {}, prompt tokens {}", of.iter().filter(|r| r.right).count(), of.iter().map(|r| r.requests).sum::<usize>(), of.iter().map(|r| r.tokens).sum::<u64>());
    }
    assert_eq!(rows.len(), if only.is_empty() { 18 } else { 9 });
}

/// agent-loop.md F.2, gated: does the local model fill the brief of `agent_run` (the goal and `done_when`) when it is asked for
/// parallel research? `KAGENT_IT=1 cargo test -p kagentd agent_run_brief_gated -- --nocapture`; four runs, every tool stubbed.
#[tokio::test]
async fn agent_run_brief_gated() {
    if std::env::var("KAGENT_IT").as_deref() != Ok("1") {
        eprintln!("skipped: KAGENT_IT=1 runs it against the local Ollama");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let catalog: BuiltinCatalog = serde_json::from_str(include_str!("../../../../config/providers.builtin.json")).unwrap();
    let store = Arc::new(ProviderStore::load(dir.path().join("providers.json"), catalog, &[]).unwrap());
    if store.provider("ollama").is_none() {
        store.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
    }
    store
        .update("ollama", |p| {
            p.models.retain(|m| m.id != "qwen2.5:7b-instruct");
            p.models.insert(0, ModelEntry { id: "qwen2.5:7b-instruct".into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch { context_window: Some(16_384), max_output_tokens: Some(2_048), supports_tool_call: Some(true), ..Default::default() }, api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() });
        })
        .unwrap();
    let search = kagent_core::tools::discover::SearchAccess::default();
    let real = full_registry_with(dir.path(), &search);
    let names: Vec<String> = real.contracts().into_iter().map(|c| c.name).filter(|n| crate::settings::DEFAULT_TOOL_GROUPS.contains(&kagent_core::tools::group_of(n))).collect();
    let machine = serde_json::json!({"distro": "Arch Linux", "kernel": "6.12", "hostname": "archbox", "user": "owner"});
    let system_prompt = crate::prompt::build(&crate::prompt::PromptInput { persona_name: "KAgent", address: "", language: "en", machine: &machine, tool_names: &names, skills_index: "", memory_block: "", memory_rule: false, permission_mode: "full", now: chrono::Local::now(), brain: "Qwen 2.5 7B (qwen2.5:7b-instruct, Ollama)", declare_core: true, whats_new: true });
    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let (events, _rx) = tokio::sync::broadcast::channel(4096);
    let cfg = AgentConfig { model_ref: "ollama::qwen2.5:7b-instruct".into(), system_prompt: system_prompt.into(), session_prompt: Default::default(), max_iterations: 6, options: kagent_core::model::ModelOptions { reasoning_level: None, max_output_tokens: Some(2_048), temperature: Some(0.0), response_schema: None, keep_alive: None, replay_reasoning: false }, privilege: Default::default(), context_tokens: 16_384, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps { services: None, hooks: None, audit: None, model: Arc::new(ProvidersClient::new(store)), tools: Arc::new(stubbed(&real, &["tool_search"])), permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])), broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)), store: sessions.clone(), events, config: Arc::new(move |_| cfg.clone()), on_rules_changed: None });
    search.attach(&agent);
    agent.set_tool_groups(Some(crate::settings::DEFAULT_TOOL_GROUPS.iter().map(|g| g.to_string()).collect()));
    agent.set_declare_source(Arc::new(|| Declare::Core));
    let (mut with_run, mut with_done) = (0, 0);
    let asks = ["Research in parallel: what uses the disk on this machine, and what uses the memory?", "Use subagents to look into the disk usage and the memory usage of this machine at the same time.", "Delegate the check of failed services and the check of the free disk space to subagents.", "Run two subagents: one for the journal errors of today, one for the largest folders in /var."];
    for (i, ask) in asks.iter().enumerate() {
        let session = sessions.create(&format!("brief{i}")).await.unwrap().id;
        agent.send(&session, (*ask).into(), Default::default()).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(240), agent.wait_idle(&session)).await;
        let runs: Vec<serde_json::Value> = agent.messages(&session).await.unwrap().into_iter().filter(|m| m.role == Role::Assistant).flat_map(|m| m.tool_calls).filter(|c| c.name == "agent_run").map(|c| c.input).collect();
        let done = runs.iter().filter(|r| r.get("done_when").is_some_and(|d| !d.to_string().trim_matches(|c| c == '"' || c == '[' || c == ']').trim().is_empty())).count();
        let others: Vec<String> = agent.messages(&session).await.unwrap().into_iter().filter(|m| m.role == Role::Assistant).flat_map(|m| m.tool_calls).map(|c| c.name).collect();
        eprintln!("brief gated {i}: calls {others:?}");
        eprintln!("brief gated {i}: {} agent_run calls, {done} with done_when; first: {}", runs.len(), runs.first().map_or("-".to_string(), |r| r.to_string().chars().take(300).collect()));
        with_run += usize::from(!runs.is_empty());
        with_done += usize::from(!runs.is_empty() && done == runs.len());
    }
    eprintln!("brief gated total: {with_run} of {} asks called agent_run, {with_done} of them with done_when in every call", asks.len());
}
