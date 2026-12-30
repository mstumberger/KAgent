//! `workflow_message` (workflows.md section 25.4, tools.md section 31): the orchestrator writes to the worker of a task of a run its
//! conversation started. The engine refuses a message that says nothing new and a third round trip without a change (section 25.3).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::agents::unasking;
use super::workflow::{args, refused, steers_past_left_out, WorkflowAccess};
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};
use crate::workflow::EngineError;

pub const DESCRIPTION: &str = "Write to the worker of one task of a workflow run this conversation started (it reads it at its next step as [from orchestrator] ...). To pass on what the owner decided, give `owner_ref` (his words copied exactly) instead of retelling them: the worker gets his message verbatim. Send a message only when the worker would act differently because of it: lead with the ask or the correction, no greeting, no thanks, no restating. An acknowledgement, a repeat, or a third round trip on one task without a change is refused: then decide yourself or ask the owner. Your words are not the owner's approval of anything.";

pub struct WorkflowMessage {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl WorkflowMessage {
    pub fn new(access: WorkflowAccess) -> Self {
        let contract = unasking(
            "workflow_message",
            DESCRIPTION,
            json!({"type":"object","required":["run","task","text"],"properties":{
                "run":{"type":"string"},
                "task":{"type":"string","description":"the task id, like T2"},
                "text":{"type":"string","description":"your own words, at most 4000 characters; may be empty with owner_ref"},
                "owner_ref":{"type":"string","description":"to pass on what the owner said in this conversation: 12 or more characters copied exactly from his message; the worker gets his whole message verbatim, marked as his"}
            }}),
        );
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageArgs {
    run: String,
    task: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    owner_ref: Option<String>,
}

#[async_trait]
impl Tool for WorkflowMessage {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: MessageArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        let (run, task) = (a.run.trim(), a.task.trim());
        // Only a run this conversation started and may see: any other answers as an id that does not exist (routes.md 12.11).
        let Some(found) = engine.run_for(&ctx.session_id, run).filter(|r| r.origin_session.as_deref() == Some(ctx.session_id.as_str())) else {
            return Ok(refused(EngineError::NotFound(format!("no run '{run}'")), "the message was not sent"));
        };
        // A worker that holds what this conversation leaves out meanwhile is not steered from here (context.md section 10).
        if let Some(refused) = steers_past_left_out(&engine, &ctx.session_id, &found) {
            return Ok(refused);
        }
        // The owner's words are looked up in this conversation only, and relayed whole or not at all (workflows.md section 25.5).
        let owner = match a.owner_ref.as_deref().filter(|r| !r.trim().is_empty()) {
            Some(excerpt) => match engine.owner_text(&ctx.session_id, &found, task, excerpt).await {
                Ok(text) => Some(text),
                Err(EngineError::Conflict(why)) => return Ok(ToolOutput::not_done(&why, "nothing was sent")),
                Err(e) => return Ok(refused(e, "the message was not sent")),
            },
            None => None,
        };
        Ok(match engine.orchestrator_message(run, task, &a.text, owner) {
            Ok(m) => ToolOutput::ok(format!("Message {} to {task} is {}.", m.id, if m.state == crate::workflow::model::Delivery::Delivered { "delivered" } else { "queued until the worker runs" })),
            Err(EngineError::Conflict(why)) => ToolOutput::not_done(&why, "do not resend it in other words: go on with your own work"),
            Err(e) => refused(e, "the message was not sent"),
        })
    }
}
