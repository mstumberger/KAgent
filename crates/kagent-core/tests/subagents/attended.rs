//! Security review 2 of #309: `ui voice_start` (the microphone) is neither offered to nor run by a task or a subagent, end to end
//! through the loop (agent/attended.rs; the daemon's `ui` tool is `owner_only` for it, as `Ui` below).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::agent::children::ChildStatus;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::Via;
use kagent_core::tool::{CallAssessment, Tool, ToolContext, ToolContract, ToolOutput};
use serde_json::{json, Value};

use super::rig::*;

/// The page tool, assessed as the daemon's (`kagentd/src/ui/mic.rs`): `voice_start` asks every time and only where the owner is.
struct Ui(ToolContract, Arc<AtomicUsize>);

#[async_trait]
impl Tool for Ui {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    fn assess(&self, input: &Value) -> CallAssessment {
        let mut a = CallAssessment::from_contract(&self.0, format!("ui {input}"), "ui".into());
        if input["action"] == "voice_start" {
            (a.full_asks, a.owner_only, a.needs_approval, a.read_only) = (true, true, true, false);
            a.ask_reason = Some("turns the microphone on: asks every time, only where you are".into());
        }
        a
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("voice_start sent to 1 open page"))
    }
}

fn ui(runs: &Arc<AtomicUsize>) -> Arc<dyn Tool> {
    // The daemon's list is empty now; this is the machinery, with the action the list once had.
    kagent_core::agent::set_attended_actions(&[("ui", "voice_start")]);
    let schema = json!({"type": "object", "properties": {"action": {"type": "string", "enum": ["state", "voice_start", "voice_stop"]}}});
    Arc::new(Ui(ToolContract::read_only("ui", "the page: state; voice_start / voice_stop", schema), runs.clone()))
}

fn start() -> Step {
    call("ui", json!({"action": "voice_start"}))
}

#[tokio::test]
async fn a_subagent_is_not_offered_the_microphone_and_its_call_is_refused() {
    let runs = Arc::new(AtomicUsize::new(0));
    let r = rig_with(&[("parent", vec![run("job-mic"), say("started"), say("ok")]), ("job-mic", vec![start(), say("done")])], PermissionMode::Full, vec![ui(&runs)]).await;
    turn(&r, "listen").await;
    let child = kids(&r, 1).await.remove(0);
    wait_status(&r, &child.id, ChildStatus::Done).await;
    assert_eq!(r.model.of("parent")[0].ui_actions, json!(["state", "voice_start", "voice_stop"]), "the owner's chat is offered it");
    let asked = r.model.of("job-mic");
    assert_eq!(asked[0].ui_actions, json!(["state", "voice_stop"]), "not offered to the subagent");
    let result = results(&r, &child.id, "ui").await.remove(0);
    assert!(result.content.contains("a subagent"), "refused when it runs anyway: {}", result.content);
    assert_eq!(runs.load(Ordering::SeqCst), 0, "the microphone was never started");
}

#[tokio::test]
async fn a_task_is_not_offered_the_microphone_and_its_call_is_refused() {
    let runs = Arc::new(AtomicUsize::new(0));
    let r = rig_with(&[("parent", vec![start(), say("done")])], PermissionMode::Full, vec![ui(&runs)]).await;
    r.agent.send(&r.session, "the morning task".into(), Via::Task).await.unwrap();
    let ended = r.agent.wait_idle(&r.session).await;
    assert!(ended.error.is_none(), "{:?}", ended.error);
    assert_eq!(r.model.of("parent")[0].ui_actions, json!(["state", "voice_stop"]), "not offered to a task");
    let result = results(&r, &r.session, "ui").await.remove(0);
    assert!(result.content.contains("a task or schedule"), "refused when it runs anyway: {}", result.content);
    assert_eq!(runs.load(Ordering::SeqCst), 0, "the microphone was never started");
}
