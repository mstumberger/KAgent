//! The routes of comparisons (workflows.md section 22.8, api.md section 13). Owner routes only: no `/api/agent/*` route, no tool, no MCP
//! tool, no schedule starts, stops, keeps or reads one (tests per surface in `agent_api/tests_workflows.rs`). The functions work on the
//! engine and are tested without a server; the handlers wrap them. Worker text passes the daemon's redactor before it leaves.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use kagent_core::workflow::budget::Limits;
use kagent_core::workflow::compare::estimate::Billing;
use kagent_providers::store::price::ModelPrice;
use kagent_core::workflow::{CompareRequest, Comparison, Engine, WorkerSpec};
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::redacted;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    pub workflow: String,
    pub project: String,
    pub goal: String,
    #[serde(default)]
    pub budget: Limits,
    pub workers: Vec<WorkerSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EstimateBody {
    pub workflow: String,
    pub workers: Vec<WorkerSpec>,
}

/// What a model costs, as the Models page says it: the owner's price, the list's or the template's; a model on this machine is free.
pub fn billing_of(providers: &kagent_providers::ProviderStore, model_ref: &str) -> Billing {
    match providers.token_price(model_ref) {
        ModelPrice::Local => Billing::Free,
        ModelPrice::Priced { price, .. } => Billing::Priced { input: price.input, output: price.output, currency: price.currency },
        ModelPrice::Unpriced => Billing::Unknown(format!("no price is set for {model_ref}")),
    }
}

/// `POST /api/compare/estimate {workflow, workers}`: what the comparison is expected to cost, from recorded runs and the prices. Nothing is
/// started or recorded; a missing price or no recorded run is "unknown" in the answer, never a number.
pub fn estimate(engine: &Arc<Engine>, providers: &kagent_providers::ProviderStore, body: &Value) -> Result<Value, HttpError> {
    let b: EstimateBody = serde_json::from_value(body.clone()).map_err(|e| shape("an estimate is {workflow, workers: [{kind, profile, model?}]}", e))?;
    let e = engine.estimate_comparison(&b.workflow, &b.workers, &|m| billing_of(providers, m))?;
    Ok(serde_json::to_value(e).unwrap_or(Value::Null))
}

fn shape(what: &str, e: serde_json::Error) -> HttpError {
    bad_request(format!("{what}: {e}"))
}

fn gone(id: &str) -> HttpError {
    HttpError(StatusCode::NOT_FOUND, "not_found", format!("no comparison '{id}'"))
}

/// `POST /api/compare`: the folder is checked like any project (sidebar.md section 3). The board is attended: the card of check commands
/// that are not approved yet can be shown.
pub async fn start(engine: &Arc<Engine>, body: &Value) -> Result<Comparison, HttpError> {
    let b: StartBody = serde_json::from_value(body.clone()).map_err(|e| shape("a comparison is {workflow, project, goal, budget: {requests?, tokens?, minutes?}, workers: [{kind, profile, model?}]}", e))?;
    let project = crate::project_api::check(&b.project).await?.to_string_lossy().to_string();
    Ok(engine.start_comparison(CompareRequest { workflow: b.workflow, project, goal: b.goal, budget: b.budget, workers: b.workers, attended: true }).await?)
}

/// The answer for the owner: the facts side by side, and the mapping only with `reveal`.
pub async fn view(engine: &Arc<Engine>, id: &str, reveal: bool) -> Result<Value, HttpError> {
    let v = engine.comparison_view(id, reveal).await.ok_or_else(|| gone(id))?;
    Ok(serde_json::to_value(v).unwrap_or(Value::Null))
}

/// The list rows: no worker, no model, no mapping.
pub fn list(engine: &Arc<Engine>, project: Option<&str>) -> Value {
    let rows: Vec<Value> = engine
        .list_comparisons(project)
        .iter()
        .map(|c| {
            json!({"id": c.id, "title": c.title, "project": c.project, "workflow": c.workflow, "state": engine.comparison_state(c), "kept": c.kept, "candidates": c.candidates.iter().map(|k| json!({"label": k.label, "state": k.state, "run": k.run})).collect::<Vec<_>>(), "createdAt": c.created_at})
        })
        .collect();
    json!({"comparisons": rows})
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApproveBody {
    hashes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeepBody {
    label: Option<String>,
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    crate::project_api::phone::may_run_in(&st, &body).await?;
    let c = start(&st.runs.engine, &body).await?;
    Ok(redacted(&st, StatusCode::CREATED, view(&st.runs.engine, &c.id, false).await?))
}

pub async fn post_estimate(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, estimate(&st.runs.engine, &st.providers, &body)?))
}

pub async fn get_list(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let project = q.get("project").map(|p| p.trim()).filter(|p| !p.is_empty());
    Ok(redacted(&st, StatusCode::OK, list(&st.runs.engine, project)))
}

pub async fn get_one(State(st): State<Arc<AppState>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let reveal = matches!(q.get("reveal").map(String::as_str), Some("1" | "true"));
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id, reveal).await?))
}

pub async fn stop(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.runs.engine.stop_comparison(&id).await?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id, false).await?))
}

/// `DELETE /api/compare/:id`: the record of a finished or stopped comparison; its runs and branches stay.
pub async fn delete(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.runs.engine.delete_comparison(&id)?;
    Ok(redacted(&st, StatusCode::OK, json!({"deleted": id})))
}

pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.runs.engine.continue_comparison(&id).await?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id, false).await?))
}

pub async fn approve(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: ApproveBody = serde_json::from_value(body).map_err(|e| shape("expected {hashes: [..]}", e))?;
    st.runs.engine.approve_compare_checks(&id, &b.hashes).await?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id, false).await?))
}

pub async fn keep(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: KeepBody = serde_json::from_value(body).map_err(|e| shape("expected {label: \"A\" | null}", e))?;
    st.runs.engine.keep_candidate(&id, b.label.as_deref())?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id, false).await?))
}

pub async fn cleanup(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let rows = st.runs.engine.cleanup_comparison(&id).await?;
    let (mut removed, mut kept) = (Vec::new(), Vec::new());
    for (label, list) in rows {
        for r in list {
            if r.removed {
                removed.push(json!({"label": label, "task": r.task, "path": r.path}));
            } else {
                kept.push(json!({"label": label, "task": r.task, "path": r.path, "why": r.why}));
            }
        }
    }
    Ok(redacted(&st, StatusCode::OK, json!({"removed": removed, "kept": kept})))
}
