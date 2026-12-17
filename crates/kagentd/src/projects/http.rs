//! The owner's routes of the registry (api.md): `POST /api/projects`, `PATCH /api/projects/{name}` (hide, name, coder profile, note) and `DELETE /api/projects/{name}`; the list is
//! `GET /api/projects` of `project_api`, which answers `added` and `available` from here. They sit in the table of `server.rs`
//! under `guard_api`: an agent token gets 403 there.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Change, Refused, Registry};
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddBody {
    path: String,
    name: Option<String>,
}

pub fn refusal(r: Refused) -> HttpError {
    match r {
        Refused::Invalid(m) => bad_request(m),
        Refused::Taken(m) => HttpError(StatusCode::CONFLICT, "conflict", m),
        Refused::Unknown(m) => not_found(m),
        Refused::Failed(m) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m),
    }
}

/// `POST /api/projects`: the checks run before anything is written.
pub async fn add(registry: &Registry, body: &Value) -> Result<super::Entry, HttpError> {
    let body: AddBody = serde_json::from_value(body.clone()).map_err(|_| bad_request("expected {path: a folder, name?: 1 to 60 characters}"))?;
    let path = crate::project_api::check(body.path.trim()).await?;
    registry.add(&path.to_string_lossy(), body.name.as_deref()).map_err(refusal)
}

pub async fn post_project(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let entry = add(&st.projects, &body).await?;
    Ok((StatusCode::CREATED, Json(json!(entry))).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PatchBody {
    hidden: Option<bool>,
    name: Option<String>,
    coder_profile: Option<String>,
    note: Option<String>,
}

const PATCH_SHAPE: &str = "expected {hidden?: true or false, name?: 1 to 60 characters, coderProfile?: a profile name or empty, note?: text} with at least one";

/// `PATCH /api/projects/{name}` `{hidden?, name?, coderProfile?, note?}`: change those fields of an entry and nothing else.
pub fn patch(registry: &Registry, name: &str, body: &Value) -> Result<super::Entry, HttpError> {
    let body: PatchBody = serde_json::from_value(body.clone()).map_err(|_| bad_request(PATCH_SHAPE))?;
    let change = Change { hidden: body.hidden, name: body.name, coder_profile: body.coder_profile, note: body.note };
    if change == Change::default() {
        return Err(bad_request(PATCH_SHAPE));
    }
    registry.update(name, &change).map_err(refusal)
}

pub async fn patch_project(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    Ok(Json(json!(patch(&st.projects, &name, &body)?)))
}

pub async fn delete_project(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    st.projects.remove(&name).map_err(refusal)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
