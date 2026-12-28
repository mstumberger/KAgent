//! The routes of evaluation sets (workflows.md section 32.7). Owner routes only: no `/api/agent/*` route, no tool, no MCP tool.

use std::path::Path as FsPath;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use kagent_core::workflow::backtest::{checkout_bytes, GIB};
use kagent_core::workflow::evalset::Revision;
use kagent_core::workflow::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::redacted;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateBody {
    name: String,
    add: Vec<String>,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviseBody {
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
    #[serde(default)]
    note: String,
}

fn shape<T: serde::de::DeserializeOwned>(what: &str, body: &Value) -> Result<T, HttpError> {
    serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("{what}: {e}")))
}

fn unreadable(why: String) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "failed", why)
}

/// Every set with its latest revision.
pub fn list(engine: &Arc<Engine>) -> Result<Value, HttpError> {
    let mut sets = Vec::new();
    for name in engine.evalset_names().map_err(unreadable)? {
        if let Some(r) = engine.evalset_revisions(&name).map_err(unreadable)?.pop() {
            sets.push(json!({"name": r.name, "revision": r.revision, "runs": r.runs.len(), "note": r.note, "createdAt": r.created_at}));
        }
    }
    Ok(json!({"sets": sets}))
}

pub fn create(engine: &Arc<Engine>, body: &Value) -> Result<Revision, HttpError> {
    let b: CreateBody = shape("a set is {name, add: [run ids], note?}", body)?;
    Ok(engine.create_set(&b.name, &b.add, &b.note)?)
}

pub fn revise(engine: &Arc<Engine>, name: &str, body: &Value) -> Result<Revision, HttpError> {
    let b: ReviseBody = shape("a revision is {add?: [run ids], remove?: [run ids], note?}", body)?;
    Ok(engine.revise_set(name, &b.add, &b.remove, &b.note)?)
}

/// The set with all its revisions (the owner's click, after the page asked).
pub async fn delete(engine: &Arc<Engine>, name: &str) -> Result<Value, HttpError> {
    engine.delete_set(name).await?;
    Ok(json!({"ok": true}))
}

/// A set's revisions, about how much each replay checks out (of the latest revision's first run) and the free space there.
pub async fn view(engine: &Arc<Engine>, name: &str) -> Result<Value, HttpError> {
    let revisions = engine.evalset_revisions(name).map_err(unreadable)?;
    let Some(latest) = revisions.last() else { return Err(HttpError(StatusCode::NOT_FOUND, "not_found", format!("no evaluation set '{name}'"))) };
    let at = latest.runs.first().and_then(|k| engine.get(&k.run).map(|r| (r.project, k.base.clone())));
    let (checkout, free) = match at {
        Some((project, base)) => {
            let disk = engine.disk_free();
            tokio::task::spawn_blocking(move || (checkout_bytes(&project, &base), disk.free_bytes(FsPath::new(&project)))).await.unwrap_or((None, None))
        }
        None => (None, None),
    };
    Ok(json!({"name": name, "revisions": revisions, "checkoutBytes": checkout, "freeGb": free.map(|f| f / GIB), "minFreeGb": engine.config().backtest_min_free_gb}))
}

pub async fn get_list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, list(&st.runs.engine)?))
}

pub async fn get_one(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, view(&st.runs.engine, &name).await?))
}

pub async fn delete_one(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    Ok(redacted(&st, StatusCode::OK, delete(&st.runs.engine, &name).await?))
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let rev = create(&st.runs.engine, &body)?;
    Ok(redacted(&st, StatusCode::CREATED, json!(rev)))
}

pub async fn post_revision(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let rev = revise(&st.runs.engine, &name, &body)?;
    Ok(redacted(&st, StatusCode::CREATED, json!(rev)))
}
