//! agent-loop.md D.4: the declarations of the real registry, in numbers; and the search on the real tools.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::declare::Declare;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::context::spec_chars;
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::session::SessionStore;
use kagent_core::tool::{ToolRegistry, ToolSpec};
use kagent_core::tools::discover::{rank, CORE_TOOLS};
use tokio_util::sync::CancellationToken;

use super::*;

struct NoModel;

#[async_trait]
impl ModelClient for NoModel {
    async fn complete(&self, _r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        anyhow::bail!("no model in this test")
    }
}

/// An agent over `registry`, with the owner's default tool groups, in the given mode.
pub(crate) async fn agent_over(registry: ToolRegistry, dir: &std::path::Path, mode: Declare) -> (Arc<Agent>, String) {
    let store = SessionStore::new(dir.join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (events, _) = tokio::sync::broadcast::channel(16);
    let cfg = AgentConfig { model_ref: "fake::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 8, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(NoModel),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_tool_groups(Some(crate::settings::DEFAULT_TOOL_GROUPS.iter().map(|g| g.to_string()).collect()));
    agent.set_declare_source(Arc::new(move || mode));
    (agent, session)
}

fn tokens(specs: &[ToolSpec]) -> usize {
    specs.iter().map(spec_chars).sum::<usize>() / kagent_core::context::CHARS_PER_TOKEN
}

#[test]
fn every_core_tool_is_a_tool_of_the_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let registry = full_registry(dir.path());
    let names: Vec<String> = registry.contracts().into_iter().map(|c| c.name).collect();
    for core in CORE_TOOLS {
        assert!(names.iter().any(|n| n == core), "{core} is in CORE_TOOLS and not in the registry");
    }
    assert!(names.len() >= 80, "the real registry has {} tools; a tool that main.rs registers and tool_catalog.rs does not would shrink it", names.len());
}

#[test]
fn the_search_finds_the_right_tool_on_the_real_registry() {
    let dir = tempfile::tempdir().unwrap();
    let specs = full_registry(dir.path()).specs();
    let top = |q: &str| rank(q, &specs, 3).into_iter().map(|h| h.name).collect::<Vec<_>>();
    for (query, wanted) in [
        ("calendar event", "calendar_events"),
        ("move a calendar event", "calendar_change"),
        ("install a package", "package"),
        ("restart a service", "systemd"),
        ("search the web", "web_search"),
        ("read a web page", "web_fetch"),
        ("tickets", "tickets"),
        ("block an ip on the router", "router_block_ip"),
        ("bluetooth device", "bluetooth_control"),
        ("volume", "audio_control"),
        ("undo a change", "undo_change"),
        ("screen watch", "screen_watch"),
        ("usage limits", "usage"),
        ("kernel module", "kernel_module"),
        ("clipboard", "clipboard"),
    ] {
        let found = top(query);
        assert!(found.contains(&wanted.to_string()), "\"{query}\" should find {wanted} in its first three: {found:?}");
    }
    assert_eq!(top("calendar_change")[0], "calendar_change", "an exact name goes first");
}

/// The numbers of agent-loop.md D.4, printed; the spec holds them.
#[tokio::test]
async fn measure_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let plain = full_registry(&dir.path().join("a"));
    let mut with_mcp = full_registry(&dir.path().join("b"));
    with_mcp.with_source(Arc::new(FakeMcp::typical()));
    let messages = [("no hint: why is my machine slow", "why is my machine slow"), ("hint desktop: pause the music", "pause the music"), ("hint calendar+tasks: what is on my calendar tomorrow", "what is on my calendar tomorrow"), ("hint change: install nginx", "install nginx")];
    let mut table: Vec<(String, usize, usize)> = Vec::new();
    for (mcp, registry) in [(false, &plain), (true, &with_mcp)] {
        for mode in [Declare::All, Declare::Core] {
            let (agent, session) = agent_over(registry.clone(), dir.path(), mode).await;
            for (label, message) in messages {
                let specs = agent.request_tools(&session, message, 0);
                table.push((format!("{} {} | {label}", if mcp { "with 12 MCP tools" } else { "no MCP tools" }, if mode == Declare::All { "all " } else { "core" }), specs.len(), tokens(&specs)));
            }
        }
    }
    println!("--- declarations: tools and tokens (declaration characters over 3), window not cut ---");
    for (label, n, t) in &table {
        println!("{label:<95} {n:>3} tools {t:>6} tokens");
    }
    // What the window cut (the hinted-groups mechanism) already saves, with `all`.
    println!("--- `all` cut to a window (0.35 of it), no MCP tools ---");
    let (agent, session) = agent_over(plain.clone(), dir.path(), Declare::All).await;
    for window in [4_096usize, 8_192, 16_384, 32_768, 131_072] {
        for (label, message) in [("no hint", "why is my machine slow"), ("hint desktop", "pause the music")] {
            let specs = agent.request_tools(&session, message, window);
            println!("window {window:>6} | {label:<13} {:>3} tools {:>6} tokens", specs.len(), tokens(&specs));
        }
    }
    let kept = agent.request_tools(&session, "What is in the file /etc/hostname?", 16_384);
    let mut groups: Vec<&str> = kept.iter().map(|t| kagent_core::tools::group_of(&t.name)).collect();
    groups.dedup();
    println!("groups kept at 16384 for a file question with `all`: {groups:?}; read_file declared: {}, settings declared: {}", kept.iter().any(|t| t.name == "read_file"), kept.iter().any(|t| t.name == "settings"));
    let rows = |mcp: bool, mode: &str, i: usize| table.iter().filter(|(l, _, _)| l.starts_with(&format!("{} {mode}", if mcp { "with 12 MCP tools" } else { "no MCP tools" }))).nth(i).cloned().unwrap();
    assert!(rows(false, "core", 0).1 < rows(false, "all ", 0).1 / 2, "core declares under half of the tools of a plain question");
    assert!(rows(true, "core", 0).2 < rows(true, "all ", 0).2, "and fewer tokens with MCP tools");
}

/// Workers of a sandboxed project (workflows.md section 29.12): every tool the daemon registers is walked; only the listed ones are
/// offered, the web only with the owner's network tick, so a tool added tomorrow is refused until it is put on the list.
#[test]
fn a_worker_of_a_sandboxed_project_has_only_the_tools_on_the_list() {
    use kagent_core::sandbox::worker_tools::{allowed, LISTED};
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<String> = full_registry(dir.path()).specs().into_iter().map(|s| s.name).collect();
    let mut with_network: Vec<&str> = names.iter().map(String::as_str).filter(|n| allowed(n, true)).collect();
    let mut without: Vec<&str> = names.iter().map(String::as_str).filter(|n| allowed(n, false)).collect();
    with_network.sort_unstable();
    without.sort_unstable();
    let always = ["ask", "edit_file", "list_dir", "load_skill", "memory_get", "memory_search", "read_file", "report_progress", "search_files", "shell", "todo_read", "todo_write", "tool_search", "write", "write_file"];
    assert_eq!(without, always, "without the tick");
    let mut web = always.to_vec();
    web.extend(["web_fetch", "web_search"]);
    web.sort_unstable();
    assert_eq!(with_network, web, "with the tick: the web too");
    for (name, _, _) in LISTED {
        assert!(names.iter().any(|n| n == name), "{name} is on the list but the daemon has no such tool");
    }
    assert!(names.len() > 100, "the walk saw the daemon's tools: {}", names.len());
    for refused in ["undo_change", "tasks", "skill_save", "settings", "terminal", "input", "agent_run", "coder_run", "process_list", "journal", "browser", "sessions"] {
        assert!(!allowed(refused, true), "{refused}");
    }
}
