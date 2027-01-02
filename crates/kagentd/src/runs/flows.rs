//! The owner's graph flows as files (flows.md sections 2.1 and 2.9, security work): `<config>/flows/<name>.yaml`, listed, read, created,
//! replaced, checked and deleted. Only the owner's routes call these. A definition is checked by the rules of `workflow::flow`, written, read
//! back and compared before it is trusted; a flow and a workflow never share a name.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::workflow::flow::{self, FlowDefinition, Known};
use kagent_core::workflow::{shipped, Definition, Engine, Kind};
use serde_json::{json, Value};

use super::{InvalidWorkflow, Runs};
use crate::tasks::store::Target;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

const MAX_BODY: usize = 64 * 1024;
const SHAPE: &str = "expected {definition: {name, description, budget?, nodes, edges}}";

fn conflict(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::CONFLICT, "conflict", msg.into())
}

fn internal(msg: String) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", msg)
}

/// `<config>/flows`, beside `<config>/workflows`.
pub fn dir_of(workflows_dir: &Path) -> PathBuf {
    workflows_dir.parent().unwrap_or(workflows_dir).join("flows")
}

/// The file names (without `.yaml`) directly in the folder. A sub-folder is the canvas's, and a name that starts with a dot is no flow.
fn stems(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "yaml")).filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())).filter(|s| !s.starts_with('.')).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// What the rules of a flow are checked against: the profiles, the workflows, the tools and the skills that exist now.
struct World<'a> {
    dir: &'a Path,
    workflows: Vec<Definition>,
    profile: &'a dyn Fn(Kind, &str) -> bool,
    engine: &'a Engine,
}

impl World<'_> {
    fn workflow(&self, name: &str) -> Result<Definition, String> {
        if let Some(d) = self.workflows.iter().find(|d| d.name == name) {
            return Ok(d.clone());
        }
        let shown: String = name.chars().take(64).flat_map(char::escape_debug).collect();
        if kagent_core::workflow::definition::valid_name(name) && self.dir.join(format!("{name}.yaml")).exists() {
            return Err(format!("`{shown}` is a flow, and a flow runs only workflows"));
        }
        Err(format!("there is no workflow `{shown}`"))
    }

    fn with<T>(&self, read: impl FnOnce(&Known) -> Result<T, String>) -> Result<T, String> {
        read(&Known {
            profile: self.profile,
            workflow: &|name| self.workflow(name),
            tool: &|tool, args| self.engine.flow_tool_problem(tool, args, None),
            skill: &|name| self.engine.flow_skill(name, None).is_some(),
        })
    }

    fn file(&self, stem: &str) -> Result<FlowDefinition, String> {
        let text = std::fs::read_to_string(self.dir.join(format!("{stem}.yaml"))).map_err(|e| format!("cannot be read: {e}"))?;
        if shipped::is_shipped(stem) || self.workflows.iter().any(|d| d.name == stem) {
            return Err("a workflow has this name: a flow and a workflow never share one".into());
        }
        self.with(|known| FlowDefinition::parse(&text, stem, known))
    }
}

/// The valid flows of `dir`, and the other files with their reasons.
pub fn catalog(dir: &Path, workflows: Vec<Definition>, profile: &dyn Fn(Kind, &str) -> bool, engine: &Engine) -> (Vec<FlowDefinition>, Vec<InvalidWorkflow>) {
    let world = World { dir, workflows, profile, engine };
    let (mut ok, mut invalid) = (Vec::new(), Vec::new());
    for stem in stems(dir) {
        match world.file(&stem) {
            Ok(def) => ok.push(def),
            Err(reason) => {
                tracing::warn!("flow {stem} is not used: {reason}");
                invalid.push(InvalidWorkflow { file: format!("{stem}.yaml"), reason });
            }
        }
    }
    (ok, invalid)
}

/// The flow `name` for a start: the reason when there is none or its file is not valid.
pub(super) fn read(workflows_dir: &Path, profile: &dyn Fn(Kind, &str) -> bool, engine: &Engine, name: &str) -> Result<FlowDefinition, String> {
    let dir = dir_of(workflows_dir);
    if flow::name_problem(name).is_some() || !dir.join(format!("{name}.yaml")).is_file() {
        let shown: String = name.chars().take(64).flat_map(char::escape_debug).collect();
        return Err(format!("no flow '{shown}'"));
    }
    let workflows = super::catalog(workflows_dir, profile).0.into_iter().map(|(d, _)| d).collect();
    World { dir: &dir, workflows, profile, engine }.file(name).map_err(|why| format!("no flow '{name}' (its file is not valid: {why})"))
}

impl Runs {
    fn flow_path(&self, name: &str) -> Result<PathBuf, HttpError> {
        if let Some(why) = flow::name_problem(name) {
            return Err(bad_request(why));
        }
        Ok(dir_of(&self.dir).join(format!("{name}.yaml")))
    }

    fn workflow_defs(&self) -> Vec<Definition> {
        self.workflows().0.into_iter().map(|(d, _)| d).collect()
    }

    pub fn flows(&self) -> (Vec<FlowDefinition>, Vec<InvalidWorkflow>) {
        catalog(&dir_of(&self.dir), self.workflow_defs(), &*self.known(), &self.engine)
    }

    /// One flow. A file that is not valid is a 404 that says why.
    pub fn flow(&self, name: &str) -> Result<FlowDefinition, HttpError> {
        let path = self.flow_path(name)?;
        if !path.is_file() {
            return Err(not_found(format!("no flow '{name}'")));
        }
        let (dir, known) = (dir_of(&self.dir), self.known());
        World { dir: &dir, workflows: self.workflow_defs(), profile: &*known, engine: &self.engine }.file(name).map_err(|why| not_found(format!("no flow '{name}' (its file is not valid: {why})")))
    }

    /// Whether a workflow of this name would take a flow's (the create and the duplicate of `defs.rs`).
    pub(super) fn is_flow_name(&self, name: &str) -> bool {
        self.flow_path(name).is_ok_and(|p| p.exists())
    }

    fn flow_body(&self, body: &Value) -> Result<Result<FlowDefinition, String>, HttpError> {
        if body.to_string().len() > MAX_BODY {
            return Err(bad_request("the definition is over 64 KB"));
        }
        let object = body.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("definition")).filter(|d| d.is_object()).ok_or_else(|| bad_request(SHAPE))?;
        let (dir, known) = (dir_of(&self.dir), self.known());
        let world = World { dir: &dir, workflows: self.workflow_defs(), profile: &*known, engine: &self.engine };
        Ok(world.with(|k| FlowDefinition::from_json(object, k)))
    }

    /// The name of a workflow, valid or not: its file is enough.
    fn workflow_has(&self, name: &str) -> bool {
        shipped::is_shipped(name) || self.dir.join(format!("{name}.yaml")).exists() || self.dir.join(format!("{name}.yml")).exists()
    }

    /// Emit, read back, compare, write atomically. The caller holds `lock`.
    fn write_flow(&self, def: &FlowDefinition) -> Result<(), HttpError> {
        let text = flow::to_yaml(def).map_err(bad_request)?;
        let (dir, known) = (dir_of(&self.dir), self.known());
        let world = World { dir: &dir, workflows: self.workflow_defs(), profile: &*known, engine: &self.engine };
        let back = world.with(|k| FlowDefinition::parse(&text, &def.name, k)).map_err(|e| internal(format!("the definition could not be written faithfully (nothing was written): {e}")))?;
        if &back != def {
            return Err(internal("the definition could not be written faithfully (nothing was written)".into()));
        }
        let failed = |e: std::io::Error| internal(format!("the file cannot be written: {e}"));
        std::fs::create_dir_all(&dir).map_err(failed)?;
        kagent_core::atomic::write_with(&self.flow_path(&def.name)?, text.as_bytes(), kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(failed)
    }

    /// POST `/api/flows`.
    pub fn create_flow(&self, body: &Value) -> Result<FlowDefinition, HttpError> {
        let def = self.flow_body(body)?.map_err(bad_request)?;
        let _guard = self.lock.lock().unwrap();
        if self.workflow_has(&def.name) {
            return Err(conflict(format!("a workflow has the name '{}': choose another name", def.name)));
        }
        if self.flow_path(&def.name)?.exists() {
            return Err(conflict(format!("a flow named '{}' exists already: choose another name, or edit it", def.name)));
        }
        self.write_flow(&def)?;
        self.drop_layout(&def.name);
        Ok(def)
    }

    /// PUT `/api/flows/:name`.
    pub fn replace_flow(&self, name: &str, body: &Value) -> Result<FlowDefinition, HttpError> {
        let path = self.flow_path(name)?;
        let def = self.flow_body(body)?.map_err(bad_request)?;
        if def.name != name {
            return Err(bad_request(format!("name: a flow keeps its name (`{name}`, not `{}`)", def.name)));
        }
        let _guard = self.lock.lock().unwrap();
        if !path.exists() {
            return Err(not_found(format!("no flow '{name}'")));
        }
        if self.workflow_has(name) {
            return Err(conflict(format!("a workflow has the name '{name}': delete this flow and create it under another name")));
        }
        self.write_flow(&def)?;
        Ok(def)
    }

    /// POST `/api/flows/:name/check`: the sentence a save would be refused with, and nothing written.
    pub fn check_flow(&self, name: &str, body: &Value) -> Result<Option<String>, HttpError> {
        self.flow_path(name)?;
        Ok(match self.flow_body(body)? {
            Err(problem) => Some(problem),
            Ok(def) if def.name != name => Some(format!("name: `{}` is not the name of this flow (`{name}`)", def.name)),
            Ok(_) if self.workflow_has(name) => Some(format!("name: a workflow has the name `{name}`: choose another name")),
            Ok(def) => flow::to_yaml(&def).err(),
        })
    }

    /// DELETE `/api/flows/:name`: the file, valid or not. A run that goes on has its own copy.
    pub fn remove_flow(&self, name: &str) -> Result<(), HttpError> {
        let path = self.flow_path(name)?;
        let _guard = self.lock.lock().unwrap();
        std::fs::remove_file(path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { not_found(format!("no flow '{name}'")) } else { internal(format!("the file cannot be removed: {e}")) })?;
        self.drop_layout(name);
        Ok(())
    }

    pub fn flows_json(&self) -> Value {
        let (flows, invalid) = self.flows();
        let rows: Vec<Value> = flows.iter().map(|d| json!({"name": d.name, "description": d.description, "nodes": d.nodes.len(), "edges": d.edges.len(), "budget": d.budget})).collect();
        json!({"flows": rows, "invalid": invalid})
    }
}

fn flow_json(def: &FlowDefinition) -> Value {
    json!({"name": def.name, "definition": def, "yaml": flow::to_yaml(def).unwrap_or_default()})
}

pub async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.runs.flows_json()).into_response())
}

/// GET `/api/flows/node-kinds` (flows.md section 3.9).
pub async fn node_kinds(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.runs.engine.flow_kinds()).into_response())
}

pub async fn get(State(st): State<Arc<AppState>>, UrlPath(name): UrlPath<String>) -> ApiResult<Response> {
    Ok(Json(flow_json(&st.runs.flow(&name)?)).into_response())
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::CREATED, Json(flow_json(&st.runs.create_flow(&body)?))).into_response())
}

pub async fn put(State(st): State<Arc<AppState>>, UrlPath(name): UrlPath<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(flow_json(&st.runs.replace_flow(&name, &body)?)).into_response())
}

pub async fn check(State(st): State<Arc<AppState>>, UrlPath(name): UrlPath<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(match st.runs.check_flow(&name, &body)? {
        None => json!({"ok": true}),
        Some(problem) => json!({"ok": false, "problem": problem}),
    })
    .into_response())
}

pub async fn delete(State(st): State<Arc<AppState>>, UrlPath(name): UrlPath<String>) -> ApiResult<Response> {
    st.runs.remove_flow(&name)?;
    st.runs.drop_schedule(&st.tasks, Target::Flow(&name));
    Ok(StatusCode::NO_CONTENT.into_response())
}
