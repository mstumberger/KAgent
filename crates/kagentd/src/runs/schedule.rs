//! The schedule of a workflow (workflows.md section 12.4): the owner's routes over the tasks module, and the `Starter` that the
//! task runner calls when a scheduled time comes.

use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Local;
use kagent_core::workflow::{Definition, RunState, StartRequest};
use serde::Deserialize;
use serde_json::{json, Value};

use super::defs::check_name;
use super::Runs;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::tasks::runner::{Started, WorkflowStarter};
use crate::tasks::store::policy::{Last, Policy};
use crate::tasks::store::{chars, Task, TaskStore};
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

    /// The schedule of `name` as the page shows it, or null.
    pub fn schedule_summary(&self, tasks: &TaskStore, name: &str) -> Value {
        let Some(task) = tasks.workflow_task(name) else { return Value::Null };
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
            "problem": self.usable(name).err(), "runs": runs})
    }

    /// The definition is gone: so is its schedule.
    pub fn drop_schedule(&self, tasks: &TaskStore, name: &str) {
        tasks.remove_workflow(name);
    }

    /// PUT `/api/workflows/:name/schedule`: true when the schedule was made.
    pub async fn put_schedule(&self, tasks: &TaskStore, name: &str, body: &Value) -> Result<bool, HttpError> {
        check_name(name)?;
        let b: ScheduleBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{schedule, goal, project, enabled?, policy?}}: {e}")))?;
        self.usable(name).map_err(bad_request)?;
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
        let kept = tasks.workflow_task(name).filter(|t| t.schedule_text() == b.schedule.trim()).and_then(|t| t.schedule);
        let schedule = match kept {
            Some(s) => s,
            None => crate::tasks::schedule::parse(&b.schedule, now).map_err(bad_request)?.ok_or_else(|| bad_request("schedule: say when, e.g. 'weekdays 08:30', 'every monday 09:00', 'every 6 hours' or a cron line: a workflow without a time is started on the board"))?,
        };
        let created = tasks.set_workflow(name, goal, &project, schedule, b.enabled, crate::tasks::schedule::stamp(now)).1;
        if let Some(policy) = b.policy {
            tasks.set_workflow_policy(name, policy);
        }
        Ok(created)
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
        if let Err(why) = self.runs.usable(&job.name) {
            return Ok(Started::NotUsable(why));
        }
        // A run of this schedule that has not ended: this time is skipped, and the record says so.
        if let Some((_, why)) = self.going(task) {
            return Ok(Started::Skipped(why));
        }
        let project = crate::project_api::check(&job.project).await.map_err(|HttpError(_, _, m)| m)?.to_string_lossy().to_string();
        let run = self.runs.engine.start_run(StartRequest { workflow: job.name.clone(), project, goal: task.what.clone(), origin_session: None, ticket: None, models: Default::default(), schedule: Some(task.id.clone()), attended: false, desk: false, trigger: None, event: None }).await.map_err(|e| chars(&e.to_string(), 400).to_string())?;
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

pub async fn get(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    check_name(&name)?;
    Ok(Json(json!({"schedule": st.runs.schedule_summary(&st.tasks, &name)})).into_response())
}

pub async fn put(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let created = st.runs.put_schedule(&st.tasks, &name, &body).await?;
    Ok((if created { StatusCode::CREATED } else { StatusCode::OK }, Json(json!({"schedule": st.runs.schedule_summary(&st.tasks, &name)}))).into_response())
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    check_name(&name)?;
    if st.tasks.remove_workflow(&name) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(crate::server::not_found(format!("'{name}' has no schedule")))
    }
}
