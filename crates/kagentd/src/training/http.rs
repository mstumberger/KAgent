//! The routes of training (training.md section 14, api.md section 3d). The work is in `Training`; these handlers parse and answer.
//! They are the owner's: the API token. No tool of the agent calls them.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::types::{BudgetConfig, RunConfig};
use crate::local_models::http::http_error;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

fn ok_json(v: Value) -> Response {
    (StatusCode::OK, Json(v)).into_response()
}

fn checked(id: &str) -> ApiResult<()> {
    super::Training::id_ok(id).then_some(()).ok_or_else(|| not_found(format!("no run {id}")))
}

/// `GET /api/training`.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok_json(st.training.overview().await))
}

/// `GET /api/training/teacher?ref=<provider>::<model>`: what the page needs to show next to a teacher: tools, place, price, the terms line.
pub async fn teacher(State(st): State<Arc<AppState>>, axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let model_ref = q.get("ref").map(String::as_str).unwrap_or("");
    let info = (st.training.teachers)(model_ref).map_err(|e| bad_request(format!("the teacher cannot be used: {e}")))?;
    Ok(ok_json(json!({"teacher": info, "priced": info.pricing.per_million.is_some() || info.local, "terms": info.terms()})))
}

/// `POST /api/training/estimate {config}`: time, cost and disk of a config, and what in it would be refused.
pub async fn estimate(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let config: RunConfig = serde_json::from_value(body.get("config").cloned().unwrap_or(body)).map_err(|e| bad_request(format!("not a run config: {e}")))?;
    let mut problems: Vec<String> = config.validate().err().into_iter().collect();
    let info = (st.training.teachers)(&config.teacher).map_err(|e| bad_request(format!("the teacher cannot be used: {e}")))?;
    problems.extend(super::budget::check_config(&config.budget, &info.pricing).err());
    let student = super::students::find(&config.student).ok_or_else(|| bad_request(format!("{} is not in the list of bases", config.student)))?;
    Ok(ok_json(json!({"estimate": super::estimate::estimate(&config, &info, &student), "problems": problems, "terms": info.terms()})))
}

/// `POST /api/training/code/preview {folder}`: the checks and the scan of a folder of the owner's code (training.md section 18.5): the counts
/// and the relative paths of the usable files, never their content.
pub async fn code_preview(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let folder = body.get("folder").and_then(Value::as_str).unwrap_or("").to_string();
    let max_kb = st.training.settings.read().unwrap().training_config().max_file_kb;
    let scan = tokio::task::spawn_blocking(move || super::code_source::scan(&folder, max_kb, 0)).await.map_err(|_| bad_request("the scan of the folder stopped"))?.map_err(bad_request)?;
    let files: Vec<&String> = scan.files.iter().take(super::code_source::MAX_EXCERPTS).collect();
    Ok(ok_json(json!({"folder": scan.folder.display().to_string(), "tracked": scan.tracked, "usable": scan.files.len(), "notRead": scan.not_read, "files": files, "leftOut": scan.left_out})))
}

/// `GET /api/training/datasets`: the registry and the licences KAgent knows (training.md section 18.5).
pub async fn datasets(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let licences: Vec<Value> = super::datasets::licences().into_iter().map(|l| json!({"id": l.id, "name": l.name})).collect();
    Ok(ok_json(json!({"datasets": st.training.datasets_list(), "licences": licences})))
}

/// `POST /api/training/datasets {path, licence?}`: 201 with the dataset.
pub async fn dataset_add(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let path = body.get("path").and_then(Value::as_str).unwrap_or("").to_string();
    let licence = body.get("licence").and_then(Value::as_str).map(String::from);
    let t = st.training.clone();
    let d = tokio::task::spawn_blocking(move || t.add_dataset(&path, licence.as_deref())).await.map_err(|_| bad_request("the reading of the dataset stopped"))?.map_err(http_error)?;
    Ok((StatusCode::CREATED, Json(json!({"dataset": d}))).into_response())
}

/// `DELETE /api/training/datasets/<id>`: the registry entry only; the files are never deleted.
pub async fn dataset_remove(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.training.remove_dataset(&id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/training/env/setup`: the owner's click on "Set up the training environment".
pub async fn env_setup(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.training.setup_env().map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"env": st.training.env_view()}))).into_response())
}

/// `DELETE /api/training/env/setup`: stop the setup.
pub async fn env_cancel(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.training.cancel_setup().map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"env": st.training.env_view()}))).into_response())
}

/// `POST /api/training/runs/<id>/use {job}`: the owner gives an offered model a job. `fast` is the fast model; `subagent:<name>` is a profile of
/// his. Nothing is switched by itself.
pub async fn use_model(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    checked(&id)?;
    let (name, model_ref) = st.training.offered_ref(&id).map_err(http_error)?;
    let job = body.get("job").and_then(Value::as_str).unwrap_or("");
    match job.split_once(':') {
        None if job == "fast" => {
            crate::settings_apply::apply(&st, json!({"fastModel": model_ref})).await?;
        }
        Some(("subagent", profile)) => {
            crate::subagents::http::put(&st.subagents.profiles, profile, &json!({"model": model_ref}), |r| st.providers.resolve(r).is_ok()).await?;
        }
        Some(("coder", _)) => return Err(bad_request("a coder profile has no model setting on this version: the profiles of the coders are built in")),
        _ => return Err(bad_request("job is `fast` or `subagent:<profile>`")),
    }
    Ok(ok_json(json!({"job": job, "model": model_ref, "name": name})))
}

/// `POST /api/training/runs {config}`: 201 with the run.
pub async fn start(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let config: RunConfig = serde_json::from_value(body.get("config").cloned().unwrap_or(body)).map_err(|e| bad_request(format!("not a run config: {e}")))?;
    let state = st.training.start(config).map_err(http_error)?;
    Ok((StatusCode::CREATED, Json(json!({"run": st.training.run_view(&state.id)}))).into_response())
}

/// `GET /api/training/runs/<id>`.
pub async fn run(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    checked(&id)?;
    st.training.run_view(&id).map(|v| ok_json(json!({"run": v}))).ok_or_else(|| not_found(format!("no run {id}")))
}

/// `POST /api/training/runs/<id>/pause`.
pub async fn pause(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    checked(&id)?;
    st.training.pause(&id).map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `POST /api/training/runs/<id>/resume {budget?}`.
pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    checked(&id)?;
    let budget: Option<BudgetConfig> = match body.and_then(|b| b.0.get("budget").cloned()).filter(|b| !b.is_null()) {
        Some(b) => Some(serde_json::from_value(b).map_err(|e| bad_request(format!("not a budget: {e}")))?),
        None => None,
    };
    st.training.resume(&id, budget).map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"run": st.training.run_view(&id)}))).into_response())
}

/// `POST /api/training/runs/<id>/cancel`.
pub async fn cancel(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    checked(&id)?;
    st.training.cancel(&id).map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `DELETE /api/training/runs/<id>`.
pub async fn remove(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    checked(&id)?;
    st.training.remove(&id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
