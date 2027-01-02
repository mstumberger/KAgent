//! The routes of the runs (workflows.md section 6, api.md section 13). The work is in functions over the engine, tested without a
//! server; the handlers wrap them. Worker text passes the daemon's redactor before it leaves (token-guard.md).

use std::sync::Arc;
use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::workflow::mailbox::Answerer;
use kagent_core::workflow::{Decision, Engine, EngineError, Run, StartRequest, TaskEdit};
use serde::Deserialize;
use serde_json::{json, Value};

use super::Runs;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

impl From<EngineError> for HttpError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Invalid(m) => bad_request(m),
            EngineError::NotFound(m) => HttpError(StatusCode::NOT_FOUND, "not_found", m),
            EngineError::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
            EngineError::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
        }
    }
}

fn shape(what: &str, e: serde_json::Error) -> HttpError {
    bad_request(format!("{what}: {e}"))
}

/// The list row of a run.
pub fn summary(run: &Run) -> Value {
    let (done, total) = run.counts();
    let needs_owner = matches!(run.state, kagent_core::workflow::RunState::AwaitingApproval | kagent_core::workflow::RunState::AwaitingChecks)
        || run.tasks.iter().any(|t| t.state == kagent_core::workflow::TaskState::NeedsOwner)
        || run.questions.iter().any(|q| q.state == kagent_core::workflow::model::QuestionState::Escalated);
    // A task that waits at a budget or a stall is the owner's to decide (workflows.md section 17.5).
    let waiting = run.tasks.iter().any(|t| Engine::hold_of(t).is_some());
    let needs_owner = needs_owner || waiting;
    json!({"id": run.id, "title": run.title, "workflow": run.workflow, "project": run.project, "state": run.state, "reason": run.reason,
        "done": done, "total": total, "needsOwner": needs_owner, "waiting": waiting, "ticket": run.ticket, "originSession": run.origin_session, "comparison": run.compare.as_ref().map(|c| json!({"id": c.comparison, "label": c.label})), "createdAt": run.created_at, "updatedAt": run.updated_at})
}

pub fn workflows_json(runs: &Runs, tasks: &crate::tasks::TaskStore) -> Value {
    let (defs, invalid) = runs.workflows();
    let rows: Vec<Value> = defs
        .iter()
        .map(|(d, shipped)| json!({"name": d.name, "description": d.description, "shipped": shipped, "steps": d.steps, "checks": d.checks, "budget": d.budget, "schedule": runs.schedule_summary(tasks, &d.name)}))
        .collect();
    json!({"workflows": rows, "invalid": invalid, "workers": runs.workers()})
}

pub fn workflow_json(runs: &Runs, tasks: &crate::tasks::TaskStore, name: &str) -> Result<Value, HttpError> {
    let (d, shipped) = runs.definition(name)?;
    Ok(json!({"name": d.name, "shipped": shipped, "definition": d, "yaml": runs.yaml(name), "schedule": runs.schedule_summary(tasks, name)}))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    pub workflow: String,
    pub project: String,
    pub goal: String,
    #[serde(default)]
    pub ticket: Option<String>,
    #[serde(default)]
    pub models: HashMap<String, String>,
    #[serde(default)]
    pub session: Option<String>,
}

/// `POST /api/runs`: the folder is checked like any project (sidebar.md section 3). `attended`: the owner can be shown the card of
/// check commands that are not approved yet (the board); Telegram cannot (workflows.md section 16.3).
pub async fn start(engine: &Arc<Engine>, body: &Value, attended: bool) -> Result<Run, HttpError> {
    let b: StartBody = serde_json::from_value(body.clone()).map_err(|e| shape("a run is {workflow, project, goal, ticket?, models?, session?}", e))?;
    let project = crate::project_api::check(&b.project).await?.to_string_lossy().to_string();
    Ok(engine.start_run(StartRequest { workflow: b.workflow, project, goal: b.goal, origin_session: b.session, ticket: b.ticket, models: b.models, schedule: None, attended, desk: false, trigger: None, event: None }).await?)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PlanAction {
    Approve,
    Reject,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanBody {
    action: PlanAction,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    tasks: Option<Vec<TaskEdit>>,
}

pub fn plan(engine: &Arc<Engine>, id: &str, body: &Value) -> Result<Run, HttpError> {
    let b: PlanBody = serde_json::from_value(body.clone()).map_err(|e| shape("expected {action: approve | reject, reason?, tasks?}", e))?;
    Ok(match b.action {
        PlanAction::Approve => engine.approve_plan(id, b.tasks)?,
        PlanAction::Reject => engine.reject_plan(id, b.reason.as_deref().unwrap_or_default())?,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DecisionBody {
    choice: Decision,
}

pub async fn decision(engine: &Arc<Engine>, id: &str, task: &str, body: &Value) -> Result<Run, HttpError> {
    let b: DecisionBody = serde_json::from_value(body.clone()).map_err(|e| shape("expected {choice: more_round | accept | drop}", e))?;
    Ok(engine.decide(id, task, b.choice).await?)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnswerBody {
    text: String,
}

pub fn answer(engine: &Arc<Engine>, id: &str, qid: &str, body: &Value) -> Result<Run, HttpError> {
    let b: AnswerBody = serde_json::from_value(body.clone()).map_err(|e| shape("expected {text}", e))?;
    engine.answer_question(id, qid, &b.text, Answerer::Owner)?;
    engine.get(id).ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("no run '{id}'")))
}

/// The text of an answer with the daemon's redactor over it, as a tool output has.
pub fn redact_text(redact: Option<&Redactor>, value: &Value) -> String {
    let text = value.to_string();
    match redact {
        Some(redact) => redact(&text),
        None => text,
    }
}

pub(crate) fn redacted(st: &AppState, status: StatusCode, value: Value) -> Response {
    let text = redact_text(st.services.redact.read().unwrap().as_ref(), &value);
    (status, [(axum::http::header::CONTENT_TYPE, "application/json")], text).into_response()
}

pub(super) fn run_json(run: &Run) -> Value {
    let mut v = serde_json::to_value(run).unwrap_or(Value::Null);
    // The limits that apply and what is used, from the gate's own functions (workflows.md section 17.8); null when nothing is limited.
    if let Some(o) = v.as_object_mut() {
        o.insert("budget".into(), kagent_core::workflow::budget_view::view(run));
        // What each task will get and whether its class picks it (workflows.md section 19.4): computed from the definition, so the page shows what runs.
        o.insert("hasClasses".into(), Value::Bool(run.definition.has_classes()));
        // What it ran with, without the recorded prompts (section 28).
        o.insert("pins".into(), super::pins::pins_json(run));
        // The hashes of the protected paths are the engine's, here and in the tasks (up to 5000 of them): the page has no use for them.
        o.remove("protectBase");
        // What the workers' commands run in, in the page's words (workflows.md section 29.8).
        if let Some(ws) = &run.worker_sandbox {
            o.insert("workerSandboxWords".into(), Value::String(kagent_core::workflow::sandbox_worker::words(ws)));
        }
    }
    if let Some(tasks) = v.get_mut("tasks").and_then(Value::as_array_mut) {
        for (json, task) in tasks.iter_mut().zip(&run.tasks) {
            if let Some(o) = json.as_object_mut() {
                o.remove("protectBase");
                o.insert("assigned".into(), serde_json::to_value(run.definition.assigned_to(task)).unwrap_or(Value::Null));
                // What the task reached, from the records (workflows.md section 27.7).
                o.insert("ladder".into(), serde_json::to_value(kagent_core::workflow::ladder::of(run, task)).unwrap_or(Value::Null));
            }
        }
    }
    v
}

/// `run_json` with the project's provider rule and the workers it refuses (workflows.md section 21): the plan gate shows them before
/// approval.
pub(super) fn run_view(st: &AppState, run: &Run) -> Value {
    let mut v = run_json(run);
    if let Some(o) = v.as_object_mut() {
        o.insert("providerRule".into(), st.runs.engine.rule_view(run));
        o.insert("rerun".into(), super::pins::rerun_view(&st.runs.engine, run));
        // The team at the gate: who can run now and what holds the approval (workflows.md section 26.3); null without a team.
        o.insert("teamView".into(), serde_json::to_value(st.runs.engine.team_view(run)).unwrap_or(Value::Null));
    }
    v
}

fn get_run(st: &AppState, id: &str) -> Result<Run, HttpError> {
    st.runs.engine.get(id).ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("no run '{id}'")))
}

pub async fn workflows(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(workflows_json(&st.runs, &st.tasks)).into_response())
}

pub async fn list(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let project = q.get("project").map(|p| p.trim()).filter(|p| !p.is_empty());
    let runs: Vec<Value> = st.runs.engine.list(project).iter().map(summary).collect();
    Ok(redacted(&st, StatusCode::OK, json!({"runs": runs})))
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    crate::project_api::phone::may_run_in(&st, &body).await?;
    let run = start(&st.runs.engine, &body, true).await?;
    Ok(redacted(&st, StatusCode::CREATED, run_view(&st, &run)))
}

pub async fn get(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &get_run(&st, &id)?)))
}

pub async fn stop(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = st.runs.engine.stop_run(&id).await?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

pub async fn pause(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = st.runs.engine.pause_run(&id).await?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = st.runs.engine.continue_run(&id).await?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

pub async fn post_plan(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = plan(&st.runs.engine, &id, &body)?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

pub async fn post_decision(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = decision(&st.runs.engine, &id, &task, &body).await?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

/// The owner removes the worktrees of finished tasks that hold nothing that would be lost (workflows.md section 13.7).
pub async fn worktrees_cleanup(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let rows = st.runs.engine.cleanup_worktrees(&id).await?;
    let (removed, kept): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.removed);
    Ok(redacted(&st, StatusCode::OK, json!({"removed": removed.iter().map(|r| json!({"task": r.task, "path": r.path})).collect::<Vec<_>>(), "kept": kept.iter().map(|r| json!({"task": r.task, "path": r.path, "why": r.why})).collect::<Vec<_>>()})))
}

/// One parked task goes on now (workflows.md section 13.4).
pub async fn task_continue(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>) -> ApiResult<Response> {
    let run = st.runs.engine.continue_parked(&id, Some(&task))?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

/// The owner starts a failed task again (workflows.md section 15.3). No tool of the Brain and no route of `/api/agent/*` does this.
pub async fn task_retry(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>) -> ApiResult<Response> {
    let run = st.runs.engine.retry_task(&id, &task).await?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignBody {
    member: String,
}

/// The owner gives a task of a team to another member (workflows.md section 26.6). No tool of the Brain and no route of `/api/agent/*`.
pub async fn task_assign(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: AssignBody = serde_json::from_value(body).map_err(|e| HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("expected {{member}}: {e}")))?;
    let run = st.runs.engine.reassign(&id, &task, &b.member).await?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

/// The owner reopens a declined finding (workflows.md section 27.6). No tool of the Brain and no route of `/api/agent/*`.
pub async fn finding_reopen(State(st): State<Arc<AppState>>, Path((id, task, finding)): Path<(String, String, String)>) -> ApiResult<Response> {
    let run = st.runs.engine.reopen_finding(&id, &task, &finding)?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

pub async fn post_answer(State(st): State<Arc<AppState>>, Path((id, qid)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = answer(&st.runs.engine, &id, &qid, &body)?;
    Ok(redacted(&st, StatusCode::OK, run_view(&st, &run)))
}

/// The changes of one task: the working tree against the last commit, only the files its worker changed (workflows.md section 8).
pub async fn task_diff(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>) -> ApiResult<Response> {
    let run = get_run(&st, &id)?;
    let t = run.task(&task).ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("no task '{task}' in this run")))?;
    // A task with its own worktree: everything it did against its base (workflows.md section 13.6).
    if let Some(tree) = &t.worktree {
        let diff = crate::diff::git::diff(std::path::Path::new(&tree.path), &tree.base_sha, None).await?;
        let files: Vec<String> = diff.files.iter().map(|f| f.path.clone()).collect();
        let diff = crate::diff::Diff::of(diff.files, diff.truncated);
        return Ok(redacted(&st, StatusCode::OK, json!({"project": tree.path, "from": tree.base_sha, "files": files, "diff": diff})));
    }
    let mut diff = crate::diff::git::diff(std::path::Path::new(&run.project), "HEAD", None).await?;
    let wanted = kagent_core::workflow::relative_files(&run.project, if t.changed_files.is_empty() { &t.files } else { &t.changed_files });
    diff.files.retain(|f| wanted.iter().any(|w| &f.path == w || f.path.starts_with(&format!("{}/", w.trim_end_matches('/')))));
    let diff = crate::diff::Diff::of(diff.files, diff.truncated);
    Ok(redacted(&st, StatusCode::OK, json!({"project": run.project, "from": "HEAD", "files": wanted, "diff": diff})))
}

pub async fn workflow_get(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    Ok(Json(workflow_json(&st.runs, &st.tasks, &name)?).into_response())
}

pub async fn workflow_post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let d = st.runs.create(&body)?;
    Ok((StatusCode::CREATED, Json(workflow_json(&st.runs, &st.tasks, &d.name)?)).into_response())
}

pub async fn workflow_put(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let d = st.runs.replace(&name, &body)?;
    Ok(Json(workflow_json(&st.runs, &st.tasks, &d.name)?).into_response())
}

pub async fn workflow_duplicate(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let d = st.runs.duplicate(&name, &body)?;
    Ok((StatusCode::CREATED, Json(workflow_json(&st.runs, &st.tasks, &d.name)?)).into_response())
}

pub async fn workflow_delete(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    st.runs.remove(&name)?;
    st.runs.drop_schedule(&st.tasks, &name);
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Takes the API token out of a text.
pub type Redactor = Arc<dyn Fn(&str) -> String + Send + Sync>;
