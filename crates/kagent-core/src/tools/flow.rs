//! `flow_run` (tools.md section 31, flows.md section 3.4, security work): the one tool over graph flows. It starts one that the owner wrote, after
//! the owner's yes, in every mode; nothing here lists, makes or changes a flow.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::workflow::{args, known_project, refused, WorkflowAccess};
use crate::audit::remote;
use crate::permission::Origin;
use crate::session::SessionOrigin;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use crate::workflow::flow::{FlowBy, FlowStart};
use crate::workflow::Engine;

pub const FLOW_DESCRIPTION: &str = "Start one of the owner's flows (a saved graph of steps) by its name. Only when the owner asks for that flow. `goal` is what this run is for. It always asks the owner first and returns the run id; follow it with workflow_status.";

pub struct FlowRunTool {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl FlowRunTool {
    pub fn new(access: WorkflowAccess) -> Self {
        let contract = ToolContract::read_only(
            "flow_run",
            FLOW_DESCRIPTION,
            json!({"type":"object","required":["flow","goal"],"properties":{
                "flow":{"type":"string","description":"the flow's name"},
                "goal":{"type":"string"},
                "project":{"type":"string","description":"a known project folder; default this conversation's"}
            }}),
        )
        .mutating(SideEffect::Workspace, Risk::Medium);
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlowArgs {
    flow: String,
    goal: String,
    #[serde(default)]
    project: Option<String>,
}

/// Why no flow is started from where this call comes from: only a turn the owner's own message started, in a conversation they sit at.
async fn not_from_here(engine: &Engine, ctx: &ToolContext) -> Option<String> {
    let agent = engine.agent();
    let origin = agent.store().meta(&ctx.session_id).await.ok().map(|m| m.origin);
    let who = agent.site(&ctx.session_id, &ctx.call_id, Origin::Chat).started_by;
    let why = match (origin, who) {
        (Some(SessionOrigin::Chat | SessionOrigin::Voice), None) if agent.attended_here(&ctx.session_id) => return None,
        (_, Some(what)) => what,
        _ => "a place the owner does not sit at",
    };
    Some(format!("not started: this is {why}, and a flow is started from a conversation only when the owner asks for it there. The owner can give it a schedule or a trigger"))
}

#[async_trait]
impl Tool for FlowRunTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let a: Option<FlowArgs> = serde_json::from_value(input.clone()).ok();
        let summary = match (&a, self.access.engine()) {
            (Some(a), Ok(engine)) => match engine.flow(&a.flow) {
                Ok(def) => def.card(a.project.as_deref().unwrap_or("this conversation's project"), &a.goal),
                Err(_) => format!("start the flow {}", crate::agent::children::cut_marked(&a.flow, 64)),
            },
            _ => "start a flow".to_string(),
        };
        // Every time and in every mode: its steps act later, when this conversation has gone on. From a phone the yes is signed, as on the route.
        CallAssessment { always_ask: true, full_asks: true, widens: true, ..CallAssessment::from_contract(&self.contract, summary, "flow_run".into()) }
    }

    /// The goal and the inputs of the steps whole: the summary cuts them, and a model that read a page wrote the goal.
    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let a: FlowArgs = serde_json::from_value(input.clone()).ok()?;
        let project = a.project.as_deref().unwrap_or("this conversation's project");
        Some(match self.access.engine().ok().and_then(|e| e.flow(&a.flow).ok()) {
            Some(def) => def.card_whole(project, &a.goal),
            None => crate::workflow::report::whole_goal(project, &a.goal),
        })
    }

    /// Refused before the owner is asked: from a place they do not sit at, and for a flow that holds more than this conversation.
    async fn precheck(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let engine = self.access.engine().ok()?;
        if let Some(why) = not_from_here(&engine, ctx).await {
            return Some(why);
        }
        let a: FlowArgs = serde_json::from_value(input.clone()).ok()?;
        engine.flow_outside(&engine.flow(&a.flow).ok()?, &engine.agent().authority(&ctx.session_id))
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: FlowArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        if let Some(why) = not_from_here(&engine, &ctx).await {
            return Ok(ToolOutput::not_done(&why, "tell the owner; nothing was started"));
        }
        let project = match known_project(&self.access, &engine, &ctx, a.project.as_deref()).await {
            Ok(p) => p,
            Err(e) => return Ok(e),
        };
        // The run's questions and report come back to this conversation (routes.md section 12.11), as with `workflow_run`.
        if !engine.may_receive_run(&ctx.session_id, &project) {
            return Ok(ToolOutput::not_done("that project's rule does not allow this conversation's models to receive its runs, so the flow was not started from here", "the owner can start it from the project's own conversation"));
        }
        // Attended only on the owner's own click: a yes by another way does not say that they are at the screen.
        let attended = remote::clicked();
        let by = FlowBy::Chat { attended, limit: engine.agent().authority(&ctx.session_id) };
        let start = FlowStart { flow: a.flow, project, goal: a.goal, origin_session: Some(ctx.session_id.clone()), by };
        Ok(match engine.start_flow(start).await {
            Ok(run) => ToolOutput::ok(format!("Started run {} of the flow {}. It goes on by itself{}. You are told when it ends or needs the owner.", run.id, run.workflow, if attended { "" } else { "; nobody answers its questions, so a step that needs the owner waits" })),
            Err(e) => refused(e, "the flow did not start"),
        })
    }
}
