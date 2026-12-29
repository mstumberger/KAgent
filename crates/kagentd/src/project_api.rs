//! The folder of a conversation over HTTP (sidebar.md section 3): `PUT /api/sessions/:id/project`,
//! `PUT /api/sessions/:id/pin`, the folder of `POST /api/sessions`, `GET /api/projects` and
//! the folder filter of `GET /api/sessions`. The work is in functions over the agent and the
//! settings, tested without a server.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use kagent_core::agent::hooks::protect;
use kagent_core::agent::Agent;
use kagent_core::session::{SessionMeta, SessionOrigin, SessionStore};
use kagent_core::tools::xdg;

use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::settings::Settings;
use crate::AppState;

pub mod phone;

const PATH_SHAPE: &str = "expected {path: a folder, or null to detach}";
const PIN_SHAPE: &str = "expected {pinned: true or false}";
const TITLE_SHAPE: &str = "expected {title: 1 to 120 characters}";
const ARCHIVE_SHAPE: &str = "expected {archived: true or false}";
/// The longest title the owner may give a conversation.
pub const TITLE_CHARS: usize = 120;

fn internal(e: anyhow::Error) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}"))
}

fn conflict(msg: &str) -> HttpError {
    HttpError(StatusCode::CONFLICT, "conflict", msg.into())
}

/// The folder a body asks for: `None` for `null` or `""` (detach).
pub fn path_of(body: &Value) -> Result<Option<String>, String> {
    match body.as_object().and_then(|m| m.get("path")) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_string())),
        _ => Err(PATH_SHAPE.into()),
    }
}

/// A folder KAgent may be attached to: the canonical path. 400 for a path that is not
/// absolute (or `~/...`), that is not a directory, or that is KAgent's own `<config>` or
/// `<data>` or inside them (the rule of `coders.md` section 3).
pub async fn check(path: &str) -> Result<PathBuf, HttpError> {
    check_with(path, protect::dirs()).await
}

/// `check` against the given `<config>` and `<data>`. The rule is `kagent_core::tools::sessions_edit::check_folder`, which the `sessions` tool uses too.
async fn check_with(path: &str, own: (PathBuf, PathBuf)) -> Result<PathBuf, HttpError> {
    kagent_core::tools::sessions_edit::check_folder(path, own).await.map_err(bad_request)
}

/// Set or clear the folder of session `id`; the answer is its meta. Every check runs
/// before anything is written. `folders`: what a phone may choose from (`phone.rs`); `None` for the window.
pub async fn set_project(agent: &Arc<Agent>, id: &str, body: &Value, folders: Option<&phone::Folders>) -> Result<SessionMeta, HttpError> {
    let current = agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    if current.origin == SessionOrigin::Subagent {
        return Err(conflict("the session of a subagent cannot be changed: it has the folder of the session that started it"));
    }
    let path = match path_of(body).map_err(bad_request)? {
        Some(path) => Some(check(&path).await?.to_string_lossy().to_string()),
        None => None,
    };
    let leaves = current.project.as_deref().filter(|now| path.as_deref() != Some(*now)).and_then(|now| agent.rule_of(now));
    phone::may_go(folders, path.as_deref().map(std::path::Path::new), leaves)?;
    agent.set_project(id, path).await.map_err(internal)
}

/// Pin or unpin session `id`.
pub async fn set_pinned(agent: &Arc<Agent>, id: &str, body: &Value) -> Result<SessionMeta, HttpError> {
    let current = agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    if current.origin == SessionOrigin::Subagent {
        return Err(conflict("the session of a subagent is not in the list: it cannot be pinned"));
    }
    let pinned = body.as_object().and_then(|m| m.get("pinned")).and_then(Value::as_bool).ok_or_else(|| bad_request(PIN_SHAPE))?;
    agent.set_pinned(id, pinned).await.map_err(internal)
}

/// The body of `PUT /api/sessions/:id/title`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TitleBody {
    title: String,
}

/// The body of `PUT /api/sessions/:id/archive`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArchiveBody {
    archived: bool,
}

/// The title a body asks for: its words on one line, 1 to `TITLE_CHARS` characters.
pub fn title_of(body: &Value) -> Result<String, String> {
    let given: TitleBody = serde_json::from_value(body.clone()).map_err(|_| TITLE_SHAPE.to_string())?;
    let title = given.title.split_whitespace().collect::<Vec<_>>().join(" ");
    match title.chars().count() {
        0 => Err("the title is empty".into()),
        n if n > TITLE_CHARS => Err(format!("the title has {n} characters: at most {TITLE_CHARS}")),
        _ => Ok(title),
    }
}

/// 409 while session `id` or one of its subagents has a turn running: it cannot be deleted or archived then.
pub async fn refuse_running(agent: &Arc<Agent>, id: &str) -> Result<(), HttpError> {
    match agent.family_running(id).await {
        Ok(true) => Err(conflict("the conversation is running: stop it first")),
        Ok(false) => Ok(()),
        Err(e) => Err(internal(e)),
    }
}

/// Rename session `id`; the answer is its meta.
pub async fn set_title(agent: &Arc<Agent>, id: &str, body: &Value) -> Result<SessionMeta, HttpError> {
    let current = agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    if current.origin == SessionOrigin::Subagent {
        return Err(conflict("the session of a subagent is not in the list: it cannot be renamed"));
    }
    let title = title_of(body).map_err(bad_request)?;
    agent.set_title(id, &title).await.map_err(internal)
}

/// Archive or unarchive session `id`; archiving needs the conversation idle.
pub async fn set_archived(agent: &Arc<Agent>, id: &str, body: &Value) -> Result<SessionMeta, HttpError> {
    let current = agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    if current.origin == SessionOrigin::Subagent {
        return Err(conflict("the session of a subagent is not in the list: it cannot be archived"));
    }
    let given: ArchiveBody = serde_json::from_value(body.clone()).map_err(|_| bad_request(ARCHIVE_SHAPE))?;
    if given.archived {
        refuse_running(agent, id).await?;
    }
    agent.set_archived(id, given.archived).await.map_err(internal)
}

/// The line "Images are sent to <provider>." was shown in session `id`: remembered once.
pub async fn set_images_notice(agent: &Arc<Agent>, id: &str) -> Result<SessionMeta, HttpError> {
    agent.store().meta(id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    agent.set_images_notice_shown(id).await.map_err(internal)
}

/// Give a session that was just created its folder (`path` is what `check` answered): the
/// field is set and the meta saved once more. No event: nobody lists the session yet.
pub async fn create_in(sessions: &SessionStore, mut meta: SessionMeta, path: PathBuf) -> Result<SessionMeta, HttpError> {
    meta.project = Some(path.to_string_lossy().to_string());
    sessions.save_meta(&meta).await.map_err(internal)?;
    Ok(meta)
}

/// `GET /api/projects`: the roots and the folders under them that look like projects.
pub async fn projects(settings: &Settings) -> Value {
    let roots = settings.desktop_prefs().project_roots;
    let expanded: Vec<String> = if roots.is_empty() { xdg::DEFAULT_PROJECT_ROOTS.iter().map(|r| xdg::expand(r)).collect::<Vec<_>>() } else { roots.iter().map(|r| xdg::expand(r)).collect() }
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let list = tokio::task::spawn_blocking(move || xdg::projects(&roots)).await.unwrap_or_default();
    let list: Vec<Value> = list
        .into_iter()
        .map(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let agents_md = std::fs::metadata(p.join("AGENTS.md")).is_ok_and(|m| m.is_file());
            json!({"path": p.to_string_lossy(), "name": name, "agentsMd": agents_md})
        })
        .collect();
    json!({"roots": expanded, "projects": list})
}

/// The sessions whose folder is `path` (canonicalized when it is a directory, else compared as it is).
pub fn in_project(all: Vec<SessionMeta>, path: &str) -> Vec<SessionMeta> {
    let wanted = std::fs::canonicalize(xdg::expand(path)).ok().filter(|p| p.is_dir()).map_or_else(|| path.to_string(), |p| p.to_string_lossy().to_string());
    all.into_iter().filter(|m| m.project.as_deref() == Some(wanted.as_str())).collect()
}

/// `GET /api/sessions` takes `parent` or `project`, not both.
pub fn list_filters(parent: Option<&str>, project: Option<&str>) -> Result<(), HttpError> {
    if parent.is_some() && project.is_some() {
        return Err(bad_request("give parent or project, not both"));
    }
    Ok(())
}

/// `POST /api/sessions` takes `project` beside the keys of `model_api`: the body without it,
/// and the folder (checked, canonical) when there is one.
pub async fn split_create(body: &Value) -> Result<(Value, Option<PathBuf>), HttpError> {
    let mut rest = body.clone();
    let Some(project) = rest.as_object_mut().and_then(|m| m.remove("project")) else { return Ok((rest, None)) };
    match project {
        Value::Null => Ok((rest, None)),
        Value::String(s) if s.trim().is_empty() => Ok((rest, None)),
        Value::String(s) => Ok((rest, Some(check(s.trim()).await?))),
        _ => Err(bad_request(PATH_SHAPE)),
    }
}

pub async fn put_project(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(set_project(&st.agent, &id, &body, phone::Folders::of(&st).await.as_ref()).await?).into_response())
}

pub async fn put_pin(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(set_pinned(&st.agent, &id, &body).await?).into_response())
}

pub async fn put_title(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(set_title(&st.agent, &id, &body).await?).into_response())
}

pub async fn put_archive(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(set_archived(&st.agent, &id, &body).await?).into_response())
}

pub async fn put_images_notice(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(set_images_notice(&st.agent, &id).await?).into_response())
}

pub async fn get_projects(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let settings = st.settings.read().unwrap().clone();
    let mut out = with_registry(projects(&settings).await, &st.projects);
    with_switches(&mut out, |folder| st.desk.is_on_folder(folder));
    Ok(Json(out).into_response())
}

/// `autoStart` on every project listed: a move to todo starts a plan there (factory.md section 12.11). The window compares no paths itself.
pub fn with_switches(answer: &mut Value, on: impl Fn(&str) -> bool) {
    for list in ["projects", "added", "available"] {
        for p in answer[list].as_array_mut().into_iter().flatten() {
            let is_on = p["path"].as_str().is_some_and(&on);
            p["autoStart"] = json!(is_on);
        }
    }
}

/// `projects` plus the registry (config.md section 30): `added` in file order, and `available`, the found projects that are not added.
/// A registry that cannot be read answers no `added`, every project as available and the reason in `registryError`.
pub fn with_registry(mut base: Value, registry: &crate::projects::Registry) -> Value {
    let (added, error) = match registry.list() {
        Ok(list) => (list, None),
        Err(e) => (Vec::new(), Some(format!("{e:?}"))),
    };
    let key = |p: &str| std::fs::canonicalize(p).map_or_else(|_| p.to_string(), |c| c.to_string_lossy().to_string());
    let taken: Vec<String> = added.iter().map(|e| key(&e.path)).collect();
    let available: Vec<Value> = base["projects"].as_array().into_iter().flatten().filter(|p| !taken.contains(&key(p["path"].as_str().unwrap_or_default()))).cloned().collect();
    base["added"] = json!(added);
    base["available"] = json!(available);
    if let Some(e) = error {
        base["registryError"] = json!(e);
    }
    base
}

#[cfg(test)]
mod tests;
