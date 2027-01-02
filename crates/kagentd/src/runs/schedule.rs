//! The schedule of a workflow (workflows.md section 12.4) or a flow (flows.md section 3.2): the owner's routes over the tasks module, and the `Starter` that the
//! task runner calls when a scheduled time comes.

use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Local;
use kagent_core::workflow::flow::{name_problem, FlowBy, FlowDefinition, FlowStart, StartBy};
use kagent_core::workflow::{Definition, RunState, StartRequest};
use serde::Deserialize;
use serde_json::{json, Value};

use super::defs::check_name;
use super::Runs;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::tasks::runner::{Started, WorkflowStarter};
use crate::tasks::store::policy::{Last, Policy};
use crate::tasks::store::{chars, Target, Task, TaskStore};
use crate::AppState;

const MAX_GOAL: usize = 8000;
const SHOWN_RUNS: usize = 5;
const SHOWN_DECISIONS: usize = 10;

impl Runs {
    /// The definition when it can run, else the sentence that says why not (a deleted one, or a file that is not valid).
    pub fn usable(&self, name: &str) -> Result<Definition, String> {
        let (defs, invalid) = self.workflows();
        if let Some((d, _)) = defs.into_iter().find(|(d, _)| d.name == name) {
            return Ok(d);
        }
        Err(match invalid.iter().find(|i| i.file == format!("{name}.yaml")) {
            Some(i) => format!("the workflow '{name}' is not usable: {}", i.reason),
            None => format!("the workflow '{name}' is not usable: it was deleted"),
        })
    }

    /// The flow when it can run and its start node allows `by`, else the sentence that says why not.
    pub fn usable_flow(&self, name: &str, by: StartBy) -> Result<FlowDefinition, String> {
        let def = self.flow(name).map_err(|HttpError(_, _, why)| format!("the flow '{name}' is not usable: {why}"))?;
        def.not_started_by(by).map_or(Ok(def), Err)
    }

    fn schedulable(&self, target: Target) -> Result<(), String> {
        match target {
            Target::Workflow(name) => self.usable(name).map(drop),
            Target::Flow(name) => self.usable_flow(name, StartBy::Schedule).map(drop),
        }
    }

    /// The schedule of `target` as the page shows it, or null.
    pub fn schedule_summary(&self, tasks: &TaskStore, target: Target) -> Value {
        let Some(task) = tasks.workflow_task(target) else { return Value::Null };
        let runs: Vec<Value> = task
            .runs
            .iter()
            .rev()
            .take(SHOWN_RUNS)
            .map(|r| {
                let run_id = r.result.as_deref().and_then(|t| t.strip_prefix("started ")).map(|t| t.split_whitespace().next().unwrap_or("").to_string()).filter(|id| id.starts_with("run_"));
                let state = run_id.as_ref().and_then(|id| self.engine.get(id)).map(|run| run.state);
                json!({"at": r.at, "status": r.status, "result": r.result, "runId": run_id, "runState": state})
            })
            .collect();
        let project = task.workflow.as_ref().map(|w| w.project.clone()).unwrap_or_default();
        let decisions = &task.decisions[task.decisions.len().saturating_sub(SHOWN_DECISIONS)..];
        json!({"id": task.id, "policy": task.policy, "decisions": decisions, "enabled": task.enabled, "scheduleText": task.schedule_text(), "goal": task.what, "project": project, "nextRun": task.next_run,
            "problem": self.schedulable(target).err(), "runs": runs})
    }

    /// The definition is gone: so is its schedule.
    pub fn drop_schedule(&self, tasks: &TaskStore, target: Target) {
        tasks.remove_workflow(target);
    }

    /// PUT `/api/workflows/:name/schedule` and `/api/flows/:name/schedule`: true when the schedule was made.
    pub async fn put_schedule(&self, tasks: &TaskStore, target: Target<'_>, body: &Value) -> Result<bool, HttpError> {
        check_target(target)?;
        let b: ScheduleBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{schedule, goal, project, enabled?, policy?}}: {e}")))?;
        self.schedulable(target).map_err(bad_request)?;
        let goal = b.goal.trim();
        if goal.is_empty() || goal.chars().count() > MAX_GOAL {
            return Err(bad_request(format!("goal: 1 to {MAX_GOAL} characters")));
        }
        if let Some(policy) = &b.policy {
            policy.check().map_err(bad_request)?;
        }
        let project = crate::project_api::check(b.project.trim()).await?.to_string_lossy().to_string();
        let now = Local::now();
        // The words the page shows ("weekdays at 08:30") are not always the words the parser reads: the same text keeps the schedule.
        let kept = tasks.workflow_task(target).filter(|t| t.schedule_text() == b.schedule.trim()).and_then(|t| t.schedule);
        let schedule = match kept {
            Some(s) => s,
            None => crate::tasks::schedule::parse(&b.schedule, now).map_err(bad_request)?.ok_or_else(|| {
                let without = if matches!(target, Target::Flow(_)) { "a flow without a time is started by hand" } else { "a workflow without a time is started on the board" };
                bad_request(format!("schedule: say when, e.g. 'weekdays 08:30', 'every monday 09:00', 'every 6 hours' or a cron line: {without}"))
            })?,
        };
        let created = tasks.set_workflow(target, goal, &project, schedule, b.enabled, crate::tasks::schedule::stamp(now)).1;
        if let Some(policy) = b.policy {
            tasks.set_workflow_policy(target, policy);
        }
        Ok(created)
    }
}

fn check_target(target: Target) -> Result<(), HttpError> {
    match target {
        Target::Workflow(name) => check_name(name),
        Target::Flow(name) => name_problem(name).map_or(Ok(()), |why| Err(bad_request(why))),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScheduleBody {
    schedule: String,
    goal: String,
    project: String,
    #[serde(default)]
    enabled: Option<bool>,
    /// Left out: the policy stays.
    #[serde(default)]
    policy: Option<Policy>,
}

/// What the task runner calls for a task of kind `workflow`.
pub struct Starter {
    runs: Arc<Runs>,
}

impl Starter {
    pub fn new(runs: Arc<Runs>) -> Self {
        Self { runs }
    }
}

#[async_trait]
impl WorkflowStarter for Starter {
    async fn start(&self, task: &Task) -> Result<Started, String> {
        let job = task.workflow.as_ref().ok_or("the task has no workflow")?;
        if let Err(why) = self.runs.schedulable(job.target()) {
            return Ok(Started::NotUsable(why));
        }
        // A run of this schedule that has not ended: this time is skipped, and the record says so.
        if let Some((_, why)) = self.going(task) {
            return Ok(Started::Skipped(why));
        }
        let project = crate::project_api::check(&job.project).await.map_err(|HttpError(_, _, m)| m)?.to_string_lossy().to_string();
        let run = match job.target() {
            Target::Workflow(name) => self.runs.engine.start_run(StartRequest { workflow: name.into(), project, goal: task.what.clone(), origin_session: None, ticket: None, models: Default::default(), schedule: Some(task.id.clone()), attended: false, desk: false, trigger: None, event: None }).await,
            Target::Flow(name) => self.runs.engine.start_flow(FlowStart { flow: name.into(), project, goal: task.what.clone(), origin_session: None, by: FlowBy::Schedule(task.id.clone()) }).await,
        };
        let run = run.map_err(|e| chars(&e.to_string(), 400).to_string())?;
        Ok(Started::Run(run.id))
    }

    fn going(&self, task: &Task) -> Option<(String, String)> {
        let going = self.runs.engine.list(None).into_iter().find(|r| r.schedule.as_deref() == Some(task.id.as_str()) && !r.state.is_final())?;
        let why = format!("{} of this schedule is still going ({})", going.id, going.state.word());
        Some((going.id, why))
    }

    fn last(&self, task: &Task) -> Option<Last> {
        let run = self.runs.engine.list(None).into_iter().filter(|r| r.schedule.as_deref() == Some(task.id.as_str())).max_by_key(|r| r.created_at)?;
        let finished = run.state.is_final().then(|| run.updated_at.with_timezone(&Local));
        Some(Last { started: run.created_at.with_timezone(&Local), finished, failed: matches!(run.state, RunState::Failed | RunState::Stopped) })
    }
}

fn shown(st: &AppState, target: Target) -> Json<Value> {
    Json(json!({"schedule": st.runs.schedule_summary(&st.tasks, target)}))
}

async fn save(st: &AppState, target: Target<'_>, body: &Value) -> ApiResult<Response> {
    let created = st.runs.put_schedule(&st.tasks, target, body).await?;
    Ok((if created { StatusCode::CREATED } else { StatusCode::OK }, shown(st, target)).into_response())
}

fn remove(st: &AppState, target: Target) -> ApiResult<Response> {
    check_target(target)?;
    if st.tasks.remove_workflow(target) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(crate::server::not_found(format!("'{}' has no schedule", target.name())))
    }
}

pub async fn get(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    check_target(Target::Workflow(&name))?;
    Ok(shown(&st, Target::Workflow(&name)).into_response())
}

pub async fn put(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    save(&st, Target::Workflow(&name), &body).await
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    remove(&st, Target::Workflow(&name))
}

pub async fn get_flow(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    check_target(Target::Flow(&name))?;
    Ok(shown(&st, Target::Flow(&name)).into_response())
}

pub async fn put_flow(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    // As the start of one: a phone's request in a folder that is none of the owner's projects needs a Step-up (remote.md section 9.2 B).
    crate::project_api::phone::may_run_in(&st, &body).await?;
    save(&st, Target::Flow(&name), &body).await
}

pub async fn delete_flow(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    remove(&st, Target::Flow(&name))
}
