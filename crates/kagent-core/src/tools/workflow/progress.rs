//! The worker tool `report_progress` (moved from workflow.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::agents::unasking;
use super::args;
use super::WorkflowAccess;
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};
use crate::workflow::model::{ProgressStep, StepStatus};

pub struct ReportProgress {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl ReportProgress {
    pub fn new(access: WorkflowAccess) -> Self {
        let contract = unasking(
            "report_progress",
            "Tell the run your own steps and how far you are: the owner sees them under your task. Call it when you start and when a step is done. `steps` is the whole list each time.",
            json!({"type":"object","required":["steps"],"properties":{"steps":{"type":"array","maxItems":20,"items":{"type":"object","required":["title","status"],"properties":{"title":{"type":"string"},"status":{"type":"string","enum":["pending","in_progress","completed"]}}}}}}),
        );
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepArg {
    title: String,
    status: StepStatus,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgressArgs {
    steps: Vec<StepArg>,
}

#[async_trait]
impl Tool for ReportProgress {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: ProgressArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        let steps = a.steps.into_iter().map(|s| ProgressStep { title: s.title.trim().to_string(), status: s.status }).collect();
        Ok(match engine.report_progress(&ctx.session_id, steps) {
            Ok(m) => ToolOutput::ok(m),
            Err(e) => ToolOutput::not_done(&e, "this tool is for a worker of a workflow run"),
        })
    }
}
