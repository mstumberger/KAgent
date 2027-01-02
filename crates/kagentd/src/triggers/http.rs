//! The routes of the triggers (api.md section 35): the owner's only. Nothing else writes a trigger: no tool, no `/api/agent/*` route, nothing
//! in MCP. A phone reads; every write from it needs a Step-up (`remote/routes.txt`).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::permission::PermissionMode;
use kagent_core::workflow::approval::Approval;
use kagent_core::workflow::flow::StartBy;
use serde::Deserialize;
use serde_json::{json, Value};

use super::fire::Triggers;
use super::store::TriggerError;
use super::{Source, Trigger, TriggerPolicy};
use crate::runs::http::redacted;
use crate::sections::TaskApproval;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::tasks::store::policy::Overlap;
use crate::tasks::store::Target;
use crate::AppState;

impl From<TriggerError> for HttpError {
    fn from(e: TriggerError) -> Self {
        match e {
            TriggerError::Invalid(m) => bad_request(m),
            TriggerError::NotFound(m) => HttpError(StatusCode::NOT_FOUND, "not_found", m),
            TriggerError::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
            TriggerError::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewTrigger {
    name: String,
    #[serde(default)]
    workflow: String,
    #[serde(default)]
    flow: Option<String>,
    definition_hash: String,
    project: String,
    goal: String,
    source: Source,
    #[serde(default)]
    policy: TriggerPolicy,
    #[serde(default)]
    on_approval: TaskApproval,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Patch {
    name: Option<String>,
    enabled: Option<bool>,
    /// Names a workflow as the target, and no flow any more.
    workflow: Option<String>,
    /// Names a flow as the target.
    flow: Option<String>,
    definition_hash: Option<String>,
    project: Option<String>,
    goal: Option<String>,
    source: Option<Source>,
    policy: Option<TriggerPolicy>,
    on_approval: Option<TaskApproval>,
}

fn body<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, HttpError> {
    serde_json::from_value(value.clone()).map_err(|e| bad_request(e.to_string()))
}

impl Triggers {
    /// The approval: the hash the owner's page showed is the workflow's and its profiles' now, else what the owner read is not what would run.
    /// With it goes what `project` and the settings are at this moment.
    fn approve(&self, target: Target, project: &str, hash: &str) -> Result<(Approval, PermissionMode), HttpError> {
        match self.starter.approval(target, project) {
            Ok(now) if now.shown == hash => Ok((now, self.starter.mode())),
            Ok(_) => Err(TriggerError::Conflict(format!("the {} or a profile of it changed meanwhile: read it again, then save", target.word())).into()),
            Err(why) => Err(bad_request(why)),
        }
    }

    pub async fn create(&self, value: &Value) -> Result<Trigger, HttpError> {
        let b: NewTrigger = body(value)?;
        let project = crate::project_api::check(b.project.trim()).await?.to_string_lossy().to_string();
        let (Approval { hash: definition_hash, parts: approved, .. }, permission_mode) = self.approve(b.flow.as_deref().map_or(Target::Workflow(&b.workflow), Target::Flow), &project, &b.definition_hash)?;
        let new = Trigger { id: String::new(), name: b.name, enabled: false, workflow: b.workflow, flow: b.flow, definition_hash, approved, permission_mode, project, goal: b.goal.trim().to_string(), source: b.source, policy: b.policy, on_approval: b.on_approval, mac: String::new(), problem: None };
        let made = self.store.create(new)?;
        self.audit(&made.id, "created", None);
        Ok(made)
    }

    /// Change what the body names. The approval stays unless the body carries `definitionHash`: a switch never renews it. The change is made on
    /// the trigger as the store has it then, so a save that took long undoes nothing that was saved meanwhile, a switch-off above all.
    pub async fn update(&self, id: &str, value: &Value) -> Result<Trigger, HttpError> {
        let b: Patch = body(value)?;
        let seen = self.store.get(id)?;
        let project = match &b.project {
            Some(p) => Some(crate::project_api::check(p.trim()).await?.to_string_lossy().to_string()),
            None => None,
        };
        // Naming one target takes the other away; both together are refused by the trigger's own check.
        let aim = |t: &Trigger| match (&b.workflow, &b.flow) {
            (None, None) => (t.workflow.clone(), t.flow.clone()),
            (w, f) => (w.clone().unwrap_or_default(), f.clone()),
        };
        let approval = match &b.definition_hash {
            Some(hash) => {
                let (to, project) = (aim(&seen), project.clone().unwrap_or(seen.project));
                Some((self.approve(to.1.as_deref().map_or(Target::Workflow(&to.0), Target::Flow), &project, hash)?, to, project))
            }
            None => None,
        };
        // What is in the file may not be what the owner wrote: they read the whole form and save it, the switch alone signs nothing.
        let whole = b.name.is_some() && (b.workflow.is_some() || b.flow.is_some()) && b.definition_hash.is_some() && b.project.is_some() && b.goal.is_some() && b.source.is_some() && b.policy.is_some() && b.on_approval.is_some();
        let (old, new) = self.store.update(id, |old| {
            if let Some(why) = old.problem.as_ref().filter(|_| !whole) {
                return Err(TriggerError::Conflict(format!("this trigger cannot be changed in part: {why}")));
            }
            let (to, project) = (aim(old), project.unwrap_or_else(|| old.project.clone()));
            let (definition_hash, approved, permission_mode) = match approval {
                Some((_, w, p)) if w != to || p != project => return Err(TriggerError::Conflict("the trigger was changed meanwhile: read it again, then save".into())),
                Some(((now, mode), ..)) => (now.hash, now.parts, mode),
                None if to != (old.workflow.clone(), old.flow.clone()) || project != old.project => return Err(TriggerError::Invalid("definitionHash: another workflow, flow or project has to be approved: send the hash of what you read".into())),
                None => (old.definition_hash.clone(), old.approved.clone(), old.permission_mode),
            };
            Ok(Trigger {
                id: old.id.clone(),
                name: b.name.unwrap_or_else(|| old.name.clone()),
                enabled: b.enabled.unwrap_or(old.enabled),
                workflow: to.0,
                flow: to.1,
                definition_hash,
                approved,
                permission_mode,
                project,
                goal: b.goal.map_or_else(|| old.goal.clone(), |g| g.trim().to_string()),
                source: b.source.unwrap_or_else(|| old.source.clone()),
                policy: b.policy.unwrap_or(old.policy),
                on_approval: b.on_approval.unwrap_or(old.on_approval),
                mac: String::new(),
                problem: None,
            })
        })?;
        // What happened while it was off, or before it asked for this, is not replayed (triggers.md sections 5 and 7).
        let anew = new.source != old.source || new.enabled != old.enabled;
        let drop_kept = anew || new.target() != old.target() || new.policy.overlap != Overlap::QueueOne;
        self.states.change(id, |s| {
            if anew {
                (s.seen, s.polled_at, s.poll) = (Default::default(), None, None);
            }
            if drop_kept {
                s.queued = None;
            }
        });
        self.wake.notify_one();
        self.audit(id, if new.enabled == old.enabled { "changed" } else if new.enabled { "enabled" } else { "disabled" }, None);
        Ok(new)
    }

    pub fn delete(&self, id: &str) -> Result<(), HttpError> {
        self.store.remove(id)?;
        self.receipts.remove(id);
        self.log.remove(id);
        self.states.remove(id);
        self.audit(id, "deleted", None);
        Ok(())
    }

    /// The owner has seen the mismatch.
    pub fn dismiss(&self, id: &str) -> Result<Trigger, HttpError> {
        let t = self.store.get(id)?;
        self.states.change(id, |s| s.mismatch = None);
        self.audit(id, "mismatchDismissed", None);
        Ok(t)
    }
}

fn answer(st: &AppState, status: StatusCode, value: Value) -> Response {
    redacted(st, status, value)
}

pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    let workflows: Vec<Value> = st.runs.workflows().0.iter().map(|(d, _)| json!({"name": d.name, "hash": st.runs.engine.workflow_hash(d)})).collect();
    let flows: Vec<Value> = st.runs.flows().0.iter().filter(|d| d.not_started_by(StartBy::Trigger).is_none()).map(|d| json!({"name": d.name, "hash": st.runs.engine.flow_hash(d)})).collect();
    answer(&st, StatusCode::OK, json!({"triggers": st.triggers.views(), "workflows": workflows, "flows": flows, "permissionMode": st.triggers.starter.mode(), "problem": st.triggers.store.problem()}))
}

pub async fn post(State(st): State<Arc<AppState>>, Json(value): Json<Value>) -> ApiResult<Response> {
    let made = st.triggers.create(&value).await?;
    Ok(answer(&st, StatusCode::CREATED, st.triggers.view(&made)))
}

pub async fn put(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(value): Json<Value>) -> ApiResult<Response> {
    let t = st.triggers.update(&id, &value).await?;
    Ok(answer(&st, StatusCode::OK, st.triggers.view(&t)))
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.triggers.delete(&id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn decisions(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.triggers.store.get(&id).map_err(HttpError::from)?;
    Ok(answer(&st, StatusCode::OK, json!({"decisions": st.triggers.log.list(&id)})))
}

pub async fn start(State(st): State<Arc<AppState>>, Path((id, hash)): Path<(String, String)>) -> ApiResult<Response> {
    let run = st.triggers.start_now(&id, &hash).await?;
    Ok(answer(&st, StatusCode::OK, json!({"run": run})))
}

pub async fn dismiss(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let t = st.triggers.dismiss(&id)?;
    Ok(answer(&st, StatusCode::OK, st.triggers.view(&t)))
}
