//! The `workflow_answer` tool (moved from workflow.rs).

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::agents::unasking;
use super::{args, refused, steers_past_left_out};
use super::WorkflowAccess;
use crate::tool::{Tool, ToolContext, ToolContract, ToolOutput};
use crate::workflow::mailbox::Answerer;
use crate::workflow::{EngineError};

pub struct WorkflowAnswer {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl WorkflowAnswer {
    pub fn new(access: WorkflowAccess) -> Self {
        let contract = unasking(
            "workflow_answer",
            "Answer a question a worker of a workflow run asked (it arrived as a message that starts with [question from ...]), with `text`; or pass it to the owner with `ask_owner: true` when you do not know or it is the owner's decision. When the owner answered it here, give `owner_ref` (his words copied exactly) so the worker gets them verbatim. Your answer is not the owner's approval of anything.",
            json!({"type":"object","required":["run","question"],"properties":{
                "run":{"type":"string"},
                "question":{"type":"string","description":"the question id, like q_1a2b3c"},
                "text":{"type":"string","description":"the answer"},
                "ask_owner":{"type":"boolean","description":"true: show the question to the owner as a card"},
                "owner_ref":{"type":"string","description":"when the owner answered it in this conversation: 12 or more characters copied exactly from his message; the worker gets his whole message verbatim, marked as his"}
            }}),
        );
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerArgs {
    run: String,
    question: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    ask_owner: bool,
    #[serde(default)]
    owner_ref: Option<String>,
}

#[async_trait]
impl Tool for WorkflowAnswer {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: AnswerArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        let (run, question) = (a.run.trim(), a.question.trim());
        if engine.get(run).is_some() && engine.run_for(&ctx.session_id, run).is_none() {
            return Ok(refused(EngineError::NotFound(format!("no run '{run}'")), "the question was not answered"));
        }
        if a.ask_owner {
            return Ok(match engine.escalate(run, question) {
                Ok(()) => ToolOutput::ok(format!("Question {question} goes to the owner as a card.")),
                Err(e) => refused(e, "the question was not passed on"),
            });
        }
        // Passing it on to the owner goes on; its own words steer no worker that holds what this conversation leaves out.
        if let Some(refused) = engine.get(run).and_then(|r| steers_past_left_out(&engine, &ctx.session_id, &r)) {
            return Ok(refused);
        }
        // The owner's words, looked up in this conversation only and relayed whole (workflows.md section 25.5).
        let owner = match a.owner_ref.as_deref().filter(|r| !r.trim().is_empty()) {
            Some(excerpt) => {
                let Some(found) = engine.get(run) else { return Ok(refused(EngineError::NotFound(format!("no run '{run}'")), "the question was not answered")) };
                let task = found.questions.iter().find(|q| q.id == question).map(|q| q.task.clone()).unwrap_or_default();
                match engine.owner_text(&ctx.session_id, &found, &task, excerpt).await {
                    Ok(text) => Some(text),
                    Err(EngineError::Conflict(why)) => return Ok(ToolOutput::not_done(&why, "nothing was sent")),
                    Err(e) => return Ok(refused(e, "the question was not answered")),
                }
            }
            None => None,
        };
        let text = a.text.as_deref().unwrap_or_default();
        if text.trim().is_empty() && owner.is_none() {
            return Ok(ToolOutput::not_done("an answer needs text", "pass text, or ask_owner: true"));
        }
        Ok(match engine.answer_with(run, question, text, Answerer::Brain, owner) {
            Ok(()) => ToolOutput::ok(format!("Answered {question}; the worker gets it.")),
            Err(e) => refused(e, "the question was not answered"),
        })
    }
}
