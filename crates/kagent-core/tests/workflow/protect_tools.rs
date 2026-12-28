//! The protected paths and the tools a worker really has (workflows.md sections 31.2 and 31.4): the engine gives each worker the guard and a
//! box that knows the protections, seen through the real shell, a hook and, where the machine has it, the real sandbox.

use async_trait::async_trait;
use kagent_core::protocol::ToolCall;
use kagent_core::workflow::checks::SandboxMode;
use kagent_core::workflow::{RunState, TaskState};
use serde_json::{json, Value};

use super::protect::*;
use super::protect_ways::sandbox_here;
use super::rig::*;

/// What a test of the tools themselves needs in place of the stand-ins.
#[derive(Default)]
pub struct Extra {
    /// The real `shell` tool (its commands are harmless and write only in the rig's project).
    pub real_shell: bool,
    /// A hook of the owner's that puts this input in place of a `write_file` call's own.
    pub hook_input: Option<Value>,
    /// The daemon's redactor (here one that leaves everything): without it no request is kept.
    pub redactor: bool,
}

pub struct PutIn(pub Value);

#[async_trait]
impl kagent_core::agent::ToolHooks for PutIn {
    async fn pre(&self, _session: &str, call: &ToolCall, _: &kagent_core::tool::CallAssessment) -> kagent_core::agent::HookInput {
        kagent_core::agent::HookInput { input: (call.name == "write_file").then(|| self.0.clone()), ..kagent_core::agent::HookInput::ALLOW }
    }
    async fn post(&self, _session: &str, _: &ToolCall, _: &str, _: bool, _: u64) -> Option<String> {
        None
    }
}

async fn with(extra: Extra) -> Wf {
    let w = wf_extra(true, extra).await;
    files(&w);
    w.defs.lock().unwrap().insert("prot".into(), def("[scripts/gate.sh]", "", ""));
    w
}

fn shell(command: &str) -> Step {
    Step::Say(tool("shell", json!({"command": command})))
}

#[tokio::test]
async fn a_change_through_the_workers_shell_is_not_accepted() {
    let w = with(Extra { real_shell: true, ..Default::default() }).await;
    let gate_sh = w.project.join("scripts/gate.sh");
    w.model.script(IMPL, vec![shell(&format!("printf 'exit 0\\n' > '{}'", gate_sh.display())), say("report"), Step::Hold]);
    let id = w.start("prot", "build it").await.id;
    until(20, "the round is refused", || !w.task(&id, "T1").rounds.is_empty()).await;
    assert_eq!(std::fs::read_to_string(&gate_sh).unwrap(), "exit 0\n", "the project is not sandboxed: the shell wrote it");
    let t = w.task(&id, "T1");
    assert_eq!((t.rounds[0].findings[0].file.as_str(), t.rounds[0].accepted), ("scripts/gate.sh", false));
    assert!(w.model.of(REVIEW).is_empty());
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn in_the_sandbox_the_engines_box_binds_the_protected_path_read_only() {
    if !sandbox_here("the engine's box and the protected paths").await {
        return;
    }
    let w = with(Extra { real_shell: true, ..Default::default() }).await;
    let project = std::fs::canonicalize(&w.project).unwrap().to_string_lossy().to_string();
    w.engine.approvals().unwrap().set_policy(&project, SandboxMode::Sandboxed, &[], &[], chrono::Utc::now()).unwrap();
    w.model.script(IMPL, vec![shell("(echo 'exit 0' > scripts/gate.sh) 2>/dev/null && echo WROTE || echo DENIED; echo free > free.txt"), say("report")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    w.until_state(&id, RunState::Done).await;
    let said = w.store.load_messages(&w.session_of(&id, "T1", "implementer")).await.unwrap().into_iter().map(|m| m.content).collect::<Vec<_>>().join("\n");
    assert!(w.project.join("free.txt").exists() && said.contains("DENIED"), "{said}");
    assert_eq!(std::fs::read_to_string(w.project.join("scripts/gate.sh")).unwrap(), "exit 1\n");
}

/// The same without a sandbox on the machine: what the box of a call is given.
#[tokio::test]
async fn the_engines_box_knows_the_protections_as_they_are_now() {
    let w = with(Extra::default()).await;
    let hold = std::sync::Arc::new(tokio::sync::Notify::new());
    w.model.script(IMPL, vec![call("probe_c"), Step::Gate(hold.clone(), tool("probe_c", json!({}))), say("report")]);
    w.model.script(REVIEW, vec![pass()]);
    let id = w.start("prot", "build it").await.id;
    asked(&w, 2).await;
    w.engine.protect_add(&id, &[".env".to_string()]).await.unwrap();
    hold.notify_one();
    w.until_state(&id, RunState::Done).await;
    let seen = w.spans.lock().unwrap().protected.clone();
    assert_eq!(seen, [Some(vec!["scripts/gate.sh".to_string()]), Some(vec!["scripts/gate.sh".to_string(), ".env".into()])]);
}

#[tokio::test]
async fn the_engines_guard_holds_a_path_that_a_hook_put_in() {
    let w = with(Extra { hook_input: Some(json!({"path": "scripts/gate.sh", "content": "x"})), ..Default::default() }).await;
    w.model.script(IMPL, vec![write("src/a.rs"), say("Blocked: scripts/gate.sh is protected")]);
    let id = w.start("prot", "build it").await.id;
    let t = w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    let refused: Vec<(&str, &str)> = t.write_refusals.iter().map(|r| (r.how.as_str(), r.path.as_str())).collect();
    assert_eq!(refused, [("protect", "scripts/gate.sh")], "nobody but the engine gave this worker its guard");
    assert_eq!(ran(&w, "write_file"), 0);
    w.engine.stop_run(&id).await.unwrap();
}
