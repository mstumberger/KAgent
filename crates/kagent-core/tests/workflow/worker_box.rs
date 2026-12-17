//! Each workflow worker gets the box of its project (workflows.md section 29.2): its calls run with the task's folder and the owner's
//! policy, the run says how its workers' commands run, a project set to not sandboxed stays as it is, and with no sandbox on the
//! machine (a fake `bwrap` on a temporary search path) a worker's shell is refused before anything runs and the run records it once.

use std::sync::Arc;

use kagent_core::workflow::checks::{ApprovalStore, SandboxMode, SandboxRunner};
use kagent_core::workflow::sandbox_worker::{words, WorkerSandbox};
use kagent_core::workflow::RunState;
use serde_json::json;

use super::rig::*;
use super::worktree::{gitify, REPORT};

const IMPL: &str = "Implement T1: build it";
const REVIEW: &str = "Review T1: build it";

fn def() -> String {
    "name: wb\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 2, then: owner}\n  - id: wrap\n    role: orchestrator\n    do: summary\n".into()
}

/// The rig with the definition `wb`, a git project, and the owner's policy when given: (mode, workers' network).
async fn setup(policy: Option<(SandboxMode, bool)>) -> (Wf, Arc<ApprovalStore>) {
    let w = wf().await;
    w.defs.lock().unwrap().insert("wb".into(), def());
    gitify(&w);
    let store = Arc::new(ApprovalStore::new(w.dir.path().join("config/check-approvals.json")));
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    if let Some((mode, network)) = policy {
        store.set_policy(&project, mode, &[], &[], chrono::Utc::now()).unwrap();
        store.set_workers(&project, network, false, chrono::Utc::now()).unwrap();
    }
    w.engine.set_approvals(store.clone());
    (w, store)
}

async fn one_run(w: &Wf, implementer: Vec<Step>) -> kagent_core::workflow::Run {
    w.model.script(IMPL, implementer);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("wb", "build it").await.id;
    w.until_state(&id, RunState::Done).await
}

#[tokio::test]
async fn each_worker_gets_the_box_of_its_project_and_the_run_says_so() {
    let (w, _) = setup(None).await;
    let run = one_run(&w, vec![Step::Say(tool("probe_c", json!({}))), say(REPORT)]).await;
    assert!(w.spans.lock().unwrap().boxes.is_empty(), "sandboxed by default: a tool that is not on the workers' list does not run");
    let implementer = w.session_of(&run.id, "T1", "implementer");
    let said = w.store.load_messages(&implementer).await.unwrap().into_iter().map(|m| m.content).collect::<Vec<_>>().join("\n");
    assert!(said.contains("not on the list of a worker of a sandboxed project"), "{said}");
    let ws = run.worker_sandbox.clone().unwrap();
    assert_eq!(ws, WorkerSandbox { mode: SandboxMode::Sandboxed, network: false, coders: false, legacy: false, missing: None });
    assert_eq!(words(&ws), "Workers' commands: in a sandbox without network; coding agents: not sandboxed");
}

#[tokio::test]
async fn a_project_set_to_not_sandboxed_stays_as_it_is_and_the_page_says_so() {
    let (w, _) = setup(Some((SandboxMode::Unsandboxed, false))).await;
    let run = one_run(&w, vec![Step::Say(tool("probe_c", json!({}))), say(REPORT)]).await;
    let tree = std::fs::canonicalize(&run.tasks[0].worktree.as_ref().unwrap().path).unwrap();
    assert_eq!(w.spans.lock().unwrap().boxes.clone(), vec![("probe_c", tree, false)], "the implementer's call ran with the box of its worktree, not sandboxed");
    assert_eq!(words(run.worker_sandbox.as_ref().unwrap()), "Workers' commands: not sandboxed: the project is set to Not sandboxed; coding agents: not sandboxed");
}

#[tokio::test]
async fn the_workers_network_is_the_owners_grant_and_asks_no_check_again() {
    let (w, store) = setup(Some((SandboxMode::Sandboxed, true))).await;
    let run = one_run(&w, vec![say(REPORT)]).await;
    assert_eq!(words(run.worker_sandbox.as_ref().unwrap()), "Workers' commands: in a sandbox with network; coding agents: not sandboxed");
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    let e = store.effective(&project);
    assert!(e.policy.worker_network && e.policy.mode == SandboxMode::Sandboxed && e.policy.network.is_empty(), "{e:?}");
    // Setting the grants and the mode again keeps the workers' fields.
    store.set_policy(&project, SandboxMode::Sandboxed, &[], &[], chrono::Utc::now()).unwrap();
    assert!(store.effective(&project).policy.worker_network);
}

#[tokio::test]
async fn no_sandbox_refuses_a_workers_shell_and_the_run_records_it_once() {
    let (w, _) = setup(None).await;
    let fake = tempfile::tempdir().unwrap();
    let bwrap = fake.path().join("bwrap");
    std::fs::write(&bwrap, "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bwrap, std::fs::Permissions::from_mode(0o755)).unwrap();
    w.engine.set_check_runner(Arc::new(SandboxRunner::new(Some(fake.path().as_os_str().to_owned()))));
    let run = one_run(&w, vec![Step::Say(tool("shell", json!({"command": "cargo test"}))), Step::Say(tool("shell", json!({"command": "ls"}))), say(REPORT)]).await;
    let ran = w.spans.lock().unwrap().entries.iter().filter(|(n, _, _)| *n == "shell").count();
    assert_eq!(ran, 0, "no worker command ran unsandboxed");
    let missing = run.worker_sandbox.as_ref().and_then(|s| s.missing.clone()).unwrap_or_default();
    assert!(missing.contains("uid map: Permission denied"), "recorded once with the probe's words: {missing}");
}
