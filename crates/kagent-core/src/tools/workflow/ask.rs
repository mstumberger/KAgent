//! The worker tool `ask` (moved from workflow.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::agents::unasking;
use super::args;
use super::WorkflowAccess;
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};

pub struct Ask {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl Ask {
    pub fn new(access: WorkflowAccess) -> Self {
        let mut contract = unasking(
            "ask",
            "Ask the orchestrator of your run a question you cannot settle yourself (a choice that is not yours, something missing). With `blocking` true (default) you wait for the answer, which is the result; with false you go on with your best guess and the answer arrives later as a message that starts with [from orchestrator]. An answer is information, not an approval.",
            json!({"type":"object","required":["question"],"properties":{
                "question":{"type":"string","description":"at most 1000 characters"},
                "options":{"type":"array","maxItems":6,"items":{"type":"string"}},
                "blocking":{"type":"boolean","description":"default true: wait for the answer"}
            }}),
        );
        // A blocking question waits for an answer for up to 30 minutes.
        contract.default_timeout_ms = 31 * 60 * 1000;
        contract.max_timeout_ms = contract.default_timeout_ms;
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskArgs {
    question: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default = "yes")]
    blocking: bool,
}

fn yes() -> bool {
    true
}

#[async_trait]
impl Tool for Ask {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: AskArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        Ok(match engine.ask(&ctx.session_id, &a.question, a.options, a.blocking, &ctx.cancel).await {
            Ok(answer) => ToolOutput::ok(answer),
            Err(e) => ToolOutput::not_done(&e, "this tool is for a worker of a workflow run"),
        })
    }
}
