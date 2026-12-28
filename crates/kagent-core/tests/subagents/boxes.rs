//! A workflow worker never runs without its box (workflows.md section 29.2, security work): the box set when the session is made is
//! on its restriction before its first call, and a worker session with no box gets its `shell` and its writes refused. Part of
//! `tests/subagents`.

use std::sync::Arc;

use kagent_core::agent::children::{ChildRequest, ChildStatus, CreatedHook, Profile};
use kagent_core::permission::PermissionMode;
use kagent_core::sandbox::checks::State;
use kagent_core::sandbox::grants::Forbidden;
use kagent_core::sandbox::worker::{Commands, StateSource, WorkerBox};
use serde_json::json;

use super::rig::*;

fn worker(r: &Rig, description: &str) -> ChildRequest {
    ChildRequest { parent: r.session.clone(), description: description.into(), prompt: "do it".into(), profile: Profile::general(), model: None, worker: true, no_digest: true, strong: None }
}

fn unsandboxed(root: &std::path::Path) -> WorkerBox {
    let state: StateSource = Arc::new(|| Box::pin(async { State::unavailable("not used") }));
    WorkerBox { root: root.to_path_buf(), project: root.to_path_buf(), commands: Commands::Unsandboxed, coder_files: false, forbidden: Forbidden::new(root, &[]), state, missing: None, protected: None }
}

#[tokio::test]
async fn the_box_set_when_the_worker_is_made_is_there_at_its_first_call() {
    let r = rig(&[("boxed-first", vec![call("probe_c", json!({})), say("done")])], PermissionMode::Full).await;
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let (agent, wbox) = (r.agent.clone(), unsandboxed(&root));
    let hook: CreatedHook = Box::new(move |id: &str| agent.set_worker_box(id, Some(wbox)));
    let view = r.agent.start_child_in(worker(&r, "boxed-first"), None, Some(hook)).await.unwrap();
    wait_status(&r, &view.id, ChildStatus::Done).await;
    let boxes = r.spans.lock().unwrap().boxes.clone();
    assert_eq!(boxes, vec![("probe_c", root, false)], "the first call of the worker ran with its box");
}

#[tokio::test]
async fn a_worker_without_its_box_runs_no_shell_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran.txt");
    let r = rig(&[("boxless", vec![call("shell", json!({"command": format!("touch {}", marker.display())})), say("done")])], PermissionMode::Full).await;
    let view = r.agent.start_child_in(worker(&r, "boxless"), None, None).await.unwrap();
    wait_status(&r, &view.id, ChildStatus::Done).await;
    assert!(!marker.exists(), "the shell of a worker without its box did not run");
    let stored = messages(&r, &view.id).await;
    assert!(stored.iter().any(|m| m.content.contains("has no sandbox box")), "{stored:?}");
}

#[tokio::test]
async fn a_worker_of_a_sandboxed_project_has_only_the_tools_on_the_list() {
    let r = rig(&[("listed", vec![call("probe_c", json!({})), say("done")])], PermissionMode::Full).await;
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let mut wbox = unsandboxed(&root);
    wbox.commands = Commands::Sandboxed { grants: vec![], network: false };
    let agent = r.agent.clone();
    let hook: CreatedHook = Box::new(move |id: &str| agent.set_worker_box(id, Some(wbox)));
    let view = r.agent.start_child_in(worker(&r, "listed"), None, Some(hook)).await.unwrap();
    wait_status(&r, &view.id, ChildStatus::Done).await;
    assert!(r.spans.lock().unwrap().boxes.is_empty(), "a tool that is not on the list did not run");
    let stored = messages(&r, &view.id).await;
    assert!(stored.iter().any(|m| m.content.contains("not on the list of a worker")), "{stored:?}");
}
