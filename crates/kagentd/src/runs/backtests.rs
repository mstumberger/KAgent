//! The routes of backtests (workflows.md section 32.7). Owner routes only, and the only callers of `start_backtest` and its siblings: no
//! `/api/agent/*` route, no tool, no MCP tool, no schedule, no trigger.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use kagent_core::workflow::backtest::{Backtest, BacktestRequest, Variant};
use kagent_core::workflow::budget::Limits;
use kagent_core::workflow::scorecard::MIN_SAMPLES;
use kagent_core::workflow::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::redacted;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartBody {
    set: String,
    #[serde(default)]
    revision: Option<u32>,
    variant: Variant,
    #[serde(default)]
    budget: Limits,
    #[serde(default = "yes")]
    remove_worktrees: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApproveBody {
    hashes: Vec<String>,
}

fn shape<T: serde::de::DeserializeOwned>(what: &str, body: &Value) -> Result<T, HttpError> {
    serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("{what}: {e}")))
}

pub async fn start(engine: &Arc<Engine>, body: &Value) -> Result<Backtest, HttpError> {
    let b: StartBody = shape("a backtest is {set, revision?, variant: {models?, profiles?}, budget: {requests?, tokens?, minutes?}, removeWorktrees?}", body)?;
    Ok(engine.start_backtest(BacktestRequest { set: b.set, revision: b.revision, variant: b.variant, budget: b.budget, remove_worktrees: b.remove_worktrees }).await?)
}

pub fn list(engine: &Arc<Engine>) -> Value {
    json!({"backtests": engine.list_backtests()})
}

pub fn view(engine: &Arc<Engine>, id: &str) -> Result<Value, HttpError> {
    let b = engine.backtest(id).ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("no backtest '{id}'")))?;
    let titles: HashMap<&str, String> = b.items.iter().filter_map(|i| engine.get(&i.source).map(|r| (i.source.as_str(), r.title))).collect();
    Ok(json!({"backtest": b, "facts": engine.backtest_facts(&b), "titles": titles, "minSamples": MIN_SAMPLES}))
}

pub async fn get_list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, list(&st.runs.engine)))
}

pub async fn get_one(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id)?))
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b = start(&st.runs.engine, &body).await?;
    Ok(redacted(&st, StatusCode::CREATED, view(&st.runs.engine, &b.id)?))
}

pub async fn stop(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.runs.engine.stop_backtest(&id).await?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id)?))
}

pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.runs.engine.continue_backtest(&id).await?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id)?))
}

pub async fn approve(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: ApproveBody = shape("expected {hashes: [..]}", &body)?;
    st.runs.engine.approve_backtest_checks(&id, &b.hashes).await?;
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &id)?))
}
