//! U3 (allow-list.md section 1.2): a program planted first in `$PATH` is what `bash -c` would start, but never what an
//! entry of the allow list runs. Its own test binary: it changes this process's PATH.

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::allowlist::{check_entry, EntryInput, Pattern};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{ToolCall, ToolCallStatus};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};

#[tokio::test]
async fn a_planted_program_in_path_is_not_what_an_entry_runs() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let planted_dir = dir.path().join("bin");
    std::fs::create_dir(&planted_dir).unwrap();
    let marker = dir.path().join("planted-ran");
    let planted = planted_dir.join("hostname");
    std::fs::write(&planted, format!("#!/bin/sh\ntouch {}\necho planted\n", marker.display())).unwrap();
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755)).unwrap();
    let old = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{old}", planted_dir.display()));

    let mut entry = check_entry(&EntryInput { program: "hostname".into(), args: vec![Pattern::Literal { value: "-s".into() }], rest: None, note: String::new() }).unwrap();
    entry.id = "al_hostname".into();
    assert!(entry.program.starts_with("/usr") || entry.program.starts_with("/bin"), "resolved in the fixed path: {}", entry.program);
    let (etx, _erx) = broadcast::channel(64);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(kagent_core::tools::shell::Shell::new()));
    let engine = Arc::new(PermissionEngine::new(PermissionMode::Full, vec![]));
    engine.allow_list().set_entries(vec![entry]);
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(common::ScriptedModel::new(vec![])),
        tools: Arc::new(tools),
        permissions: engine.clone(),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(5)),
        store: SessionStore::new(dir.path().join("sessions")).unwrap(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    // In `full` a plain command runs without a card through `bash -c`: the planted one starts (the contrast).
    let call = |id: &str, c: &str| ToolCall { id: id.into(), name: "shell".into(), input: json!({"command": c}) };
    let (msg, status) = agent.execute_call("s", "t", &call("c1", "hostname -f"), &CancellationToken::new(), PrivilegeMethod::None).await;
    assert_eq!(status, ToolCallStatus::Ok);
    assert!(msg.content.contains("planted") && marker.exists(), "bash -c takes PATH: {}", msg.content);
    std::fs::remove_file(&marker).unwrap();
    // In `ask` the entry decides, and runs its own program.
    engine.set_mode(PermissionMode::Ask);
    let (msg, status) = agent.execute_call("s", "t", &call("c2", "hostname -s"), &CancellationToken::new(), PrivilegeMethod::None).await;
    std::env::set_var("PATH", old);
    assert_eq!(status, ToolCallStatus::Ok, "{}", msg.content);
    assert!(!msg.content.trim().is_empty() && !msg.content.contains("planted"), "{}", msg.content);
    assert!(!marker.exists(), "the planted program never ran");
}
