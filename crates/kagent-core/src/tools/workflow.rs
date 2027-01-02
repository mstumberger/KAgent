//! The tools over workflow runs (tools.md section 31, workflows.md section 5): for the Brain `workflow_run`,
//! `workflow_status`, `workflow_stop`, `workflow_answer` and `workflow_message` (its own file); for a worker of a run `report_progress` and `ask`. The worker tools
//! are offered only to a worker and refused at execution to every other session (`agent::children`); the tools here refuse
//! again, so a registry without that filter is still safe.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock, Weak};

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::children::authority::Authority;
use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use crate::workflow::{report, Engine, EngineError, Run, StartRequest};

mod answer;
mod ask;
mod progress;
pub use answer::WorkflowAnswer;
pub use ask::Ask;
pub use progress::ReportProgress;

/// Whether a path is one of the known projects: its canonical form when it is.
pub type ProjectCheck = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// How the tools reach the engine (the daemon attaches it once it exists, as `AgentAccess` does for the agent).
#[derive(Clone, Default)]
pub struct WorkflowAccess {
    engine: Arc<OnceLock<Weak<Engine>>>,
    projects: Arc<RwLock<Option<ProjectCheck>>>,
    /// The stored pull request lines of the daemon's watches (`workflow_pulls.rs`); none: not available.
    pub(super) readiness: Arc<RwLock<Option<super::workflow_pulls::ReadinessLines>>>,
}

impl WorkflowAccess {
    pub fn attach(&self, engine: &Arc<Engine>) {
        let _ = self.engine.set(Arc::downgrade(engine));
    }

    pub fn set_project_check(&self, check: ProjectCheck) {
        *self.projects.write().unwrap() = Some(check);
    }

    pub fn register(&self, registry: &mut ToolRegistry) {
        registry.register(Arc::new(WorkflowRun::new(self.clone())));
        registry.register(Arc::new(super::flow::FlowRunTool::new(self.clone())));
        registry.register(Arc::new(WorkflowStatus::new(self.clone())));
        registry.register(Arc::new(WorkflowStop::new(self.clone())));
        registry.register(Arc::new(WorkflowAnswer::new(self.clone())));
        registry.register(Arc::new(super::workflow_message::WorkflowMessage::new(self.clone())));
        registry.register(Arc::new(ReportProgress::new(self.clone())));
        registry.register(Arc::new(Ask::new(self.clone())));
    }

    pub(super) fn engine(&self) -> Result<Arc<Engine>, ToolOutput> {
        self.engine.get().and_then(Weak::upgrade).ok_or_else(|| ToolOutput::error("workflows are not available: the engine is not attached"))
    }
}

pub(super) fn refused(e: EngineError, what: &str) -> ToolOutput {
    match e {
        EngineError::NotFound(m) => ToolOutput::not_done(&m, "call workflow_status to see the runs"),
        EngineError::Invalid(m) | EngineError::Conflict(m) => ToolOutput::not_done(&format!("{what}: {m}"), "fix that and call again"),
        EngineError::Failed(m) => ToolOutput::error(m),
    }
}

pub(super) fn args<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, ToolOutput> {
    let input = if input.is_null() { json!({}) } else { input };
    serde_json::from_value::<T>(input).map_err(|e| ToolOutput::error(format!("the input is not valid: {e}")))
}

/// The refusal of a word of `session` to a worker of `run` that holds what the conversation leaves out: the run was started before that
/// and goes on, but it is not steered from there (context.md section 10).
pub(super) fn steers_past_left_out(engine: &Engine, session: &str, run: &Run) -> Option<ToolOutput> {
    let limit = Authority { left_out: engine.agent().authority(session).left_out, ..Default::default() };
    let why = engine.worker_outside(&run.definition, &limit)?;
    Some(ToolOutput::not_done(&why.replacen("not started: ", "", 1), "nothing was sent; tell the owner"))
}

/// The project a run is started in: a known one, or the folder of the conversation.
pub(super) async fn known_project(access: &WorkflowAccess, engine: &Engine, ctx: &ToolContext, asked: Option<&str>) -> Result<String, ToolOutput> {
    match asked.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            let check = access.projects.read().unwrap().clone();
            check.map_or_else(|| Some(p.to_string()), |c| c(p)).ok_or_else(|| ToolOutput::not_done(&format!("'{p}' is not a known project"), "call projects to list them, or leave project out"))
        }
        None => engine.agent().project(&ctx.session_id).await.ok().flatten().ok_or_else(|| ToolOutput::not_done("this conversation has no project folder", "pass project (a known project)")),
    }
}

// ------------------------------------------------------------------ workflow_run

pub const RUN_DESCRIPTION: &str = "Start a workflow run: a saved recipe in which a planner splits a job into tasks (the owner approves the plan), an implementer does each task and a reviewer checks it, back and forth until it passes. Use it when the owner asks to run a workflow or to have a job planned, built and reviewed by separate agents. `workflow` is plan-implement-review, implement-review, plan-only or review-only (or one the owner added); `goal` is the whole job. It asks the owner first and returns the run id at once; the run goes on by itself and you hear when it ends or needs the owner.";

pub struct WorkflowRun {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl WorkflowRun {
    pub fn new(access: WorkflowAccess) -> Self {
        let contract = ToolContract::read_only(
            "workflow_run",
            RUN_DESCRIPTION,
            json!({"type":"object","required":["workflow","goal"],"properties":{
                "workflow":{"type":"string","description":"the workflow's name, for example plan-implement-review"},
                "goal":{"type":"string","description":"the whole job, as the owner would say it"},
                "project":{"type":"string","description":"a known project folder; default the folder of this conversation"},
                "ticket":{"type":"string","description":"optional: the key of the ticket the run's tasks hang under"}
            }}),
        )
        .mutating(SideEffect::Workspace, Risk::Medium);
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunArgs {
    workflow: String,
    goal: String,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    ticket: Option<String>,
}

#[async_trait]
impl Tool for WorkflowRun {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let a: Option<RunArgs> = serde_json::from_value(input.clone()).ok();
        let summary = match (&a, self.access.engine()) {
            (Some(a), Ok(engine)) => match engine.definition(&a.workflow) {
                Ok(def) => report::card(&def, a.project.as_deref().unwrap_or("this conversation's project"), &a.goal),
                Err(_) => format!("run the workflow {}", a.workflow),
            },
            _ => "run a workflow".to_string(),
        };
        // Out loud from voice in every mode: it starts agents that change files.
        CallAssessment { always_ask: true, ..CallAssessment::from_contract(&self.contract, summary, "workflow_run".into()) }
    }

    /// The goal whole: the summary cuts it, and a model that read a page wrote it.
    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let a: RunArgs = serde_json::from_value(input.clone()).ok()?;
        let ticket = a.ticket.map(|t| format!("Ticket: {t}\n")).unwrap_or_default();
        Some(format!("{ticket}{}", report::whole_goal(a.project.as_deref().unwrap_or("this conversation's project"), &a.goal)))
    }

    /// A workflow with a worker that holds more than this conversation is refused before the owner is asked (agents.md section 2c).
    async fn precheck(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let a: RunArgs = serde_json::from_value(input.clone()).ok()?;
        let engine = self.access.engine().ok()?;
        let def = engine.definition(&a.workflow).ok()?;
        engine.worker_outside(&def, &engine.agent().authority(&ctx.session_id))
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: RunArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        let project = match known_project(&self.access, &engine, &ctx, a.project.as_deref()).await {
            Ok(p) => p,
            Err(e) => return Ok(e),
        };
        // The run's questions and report come back to this conversation: a run of a project whose rule does not allow this turn's
        // models is not started from it (routes.md section 12.11). The decision is the one every door asks.
        if !engine.may_receive_run(&ctx.session_id, &project) {
            return Ok(ToolOutput::not_done("that project's rule does not allow this conversation's models to receive its runs, so the run was not started from here", "the owner can start it from the project's own conversation or from the Runs page"));
        }
        // Only a conversation the owner is in (chat, voice) can be shown the card of unapproved check commands; a task's, an alert's
        // or Telegram's run with such commands does not start (workflows.md section 16.3).
        let origin = engine.agent().store().meta(&ctx.session_id).await.ok().map(|m| m.origin);
        let attended = matches!(origin, Some(crate::session::SessionOrigin::Chat | crate::session::SessionOrigin::Voice));
        let req = StartRequest { workflow: a.workflow, project, goal: a.goal, origin_session: Some(ctx.session_id.clone()), ticket: a.ticket, models: HashMap::new(), schedule: None, attended, desk: false, trigger: None, event: None };
        Ok(match engine.start_run_from(req, &engine.agent().authority(&ctx.session_id)).await {
            Ok(run) => ToolOutput::ok(format!("Started run {} \"{}\" ({}): {}. It goes on by itself; ask workflow_status for how it is doing. You are told when it ends or needs the owner.", run.id, run.title, run.workflow, run.state.word())),
            Err(e) => refused(e, "the run did not start"),
        })
    }
}

// ------------------------------------------------------------------ workflow_status and workflow_stop

pub struct WorkflowStatus {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl WorkflowStatus {
    pub fn new(access: WorkflowAccess) -> Self {
        let mut contract = ToolContract::read_only(
            "workflow_status",
            "How workflow runs are doing: one run (its id from workflow_run) with its tasks and open questions, or without `run` the runs of this conversation's project. With `scorecard: true` instead: the owner's scorecard of facts per role, worker and model counted from finished runs (read only; `workflow` and `days` filter it). With `run` and `pull_requests: true`: the stored state of that run's watched pull requests, one fixed sentence each (read only, never a fresh call to GitHub; refused while the owner has watching switched off).",
            json!({"type":"object","properties":{"run":{"type":"string","description":"a run id, like run_1a2b3c4d"},"scorecard":{"type":"boolean","description":"show the scorecard instead of a run"},"workflow":{"type":"string","description":"scorecard only: one workflow's name"},"days":{"type":"integer","description":"scorecard only: tasks that ended within this many days"},"pull_requests":{"type":"boolean","description":"with run: the stored readiness of that run's pull requests, read only"}}}),
        );
        contract.concurrency_safe = true;
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunRef {
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    scorecard: bool,
    #[serde(default)]
    workflow: Option<String>,
    #[serde(default)]
    days: Option<u32>,
    #[serde(default)]
    pull_requests: bool,
}

#[async_trait]
impl Tool for WorkflowStatus {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: RunRef = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        if a.scorecard {
            return Ok(ToolOutput::ok(engine.scorecard_text_in(Some(&ctx.session_id), a.workflow, a.days)));
        }
        if a.pull_requests {
            return Ok(super::workflow_pulls::answer(&self.access, a.run.as_deref(), |id| engine.run_for(&ctx.session_id, id).map(|r| r.id)));
        }
        if let Some(id) = a.run.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            return Ok(match engine.run_for(&ctx.session_id, id) {
                Some(run) => ToolOutput::ok(report::status(&run)),
                None => ToolOutput::not_done(&format!("no run '{id}'"), "call workflow_status without run to list them"),
            });
        }
        let project = engine.agent().project(&ctx.session_id).await.ok().flatten();
        let runs = engine.list_for(&ctx.session_id, project.as_deref());
        if runs.is_empty() {
            return Ok(ToolOutput::ok("No workflow runs yet."));
        }
        let lines: Vec<String> = runs.iter().take(20).map(|r| format!("{} \"{}\" ({}{}): {}, {} of {} tasks done", r.id, r.title, r.workflow, report::candidate_note(r), r.state.word(), r.counts().0, r.counts().1)).collect();
        Ok(ToolOutput::ok(lines.join("\n")))
    }
}

pub struct WorkflowStop {
    contract: ToolContract,
    access: WorkflowAccess,
}

impl WorkflowStop {
    pub fn new(access: WorkflowAccess) -> Self {
        let contract = ToolContract::read_only("workflow_stop", "Stop a workflow run: its workers are cancelled and its unfinished tasks are marked stopped. It cannot be continued. It asks the owner first.", json!({"type":"object","required":["run"],"properties":{"run":{"type":"string"}}}))
            .mutating(SideEffect::Workspace, Risk::Low);
        Self { contract, access }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopArgs {
    run: String,
}

#[async_trait]
impl Tool for WorkflowStop {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let run = input.get("run").and_then(Value::as_str).unwrap_or("?");
        CallAssessment { always_ask: true, ..CallAssessment::from_contract(&self.contract, format!("stop the workflow run {run}"), "workflow_stop".into()) }
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let a: StopArgs = match args(input) {
            Ok(a) => a,
            Err(e) => return Ok(e),
        };
        let engine = match self.access.engine() {
            Ok(e) => e,
            Err(e) => return Ok(e),
        };
        // A run this turn may not receive is answered as one that does not exist: the same branch, the same words (routes.md 12.11).
        if engine.get(a.run.trim()).is_some() && engine.run_for(&ctx.session_id, a.run.trim()).is_none() {
            return Ok(refused(EngineError::NotFound(format!("no run '{}'", a.run.trim())), "the run was not stopped"));
        }
        // A candidate belongs to its comparison: the owner stops them together on the Compare page (workflows.md section 22.2).
        if engine.get(a.run.trim()).is_some_and(|r| r.compare.is_some()) {
            return Ok(ToolOutput::not_done("this run belongs to a comparison: the owner stops it on the Compare page", "tell the owner; nothing was stopped"));
        }
        Ok(match engine.stop_run(a.run.trim()).await {
            Ok(run) => ToolOutput::ok(format!("Run {} is stopped; its unfinished tasks are marked stopped.", run.id)),
            Err(e) => refused(e, "the run was not stopped"),
        })
    }
}
