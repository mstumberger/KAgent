//! Where the boxes of the Flows canvas stand (flow-canvas.md section 10): `<config>/flows/layouts/<name>.json` for a workflow or a flow (they never
//! share a name) and `.map.json` for the Map, beside the definitions and never inside them. Only a picture: a file that cannot be read counts as none.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::defs::check_name;
use super::Runs;
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

pub const MAX_NODES: usize = 200;
const MAX_ID: usize = 200;
const MAX_AT: f64 = 100_000.0;
/// A workflow's name never starts with a dot, so this is no workflow's file.
const MAP: &str = ".map";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct At {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub version: u32,
    pub nodes: BTreeMap<String, At>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { version: 1, nodes: BTreeMap::new() }
    }
}

impl Layout {
    fn check(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("version: 1, not {}", self.version));
        }
        if self.nodes.len() > MAX_NODES {
            return Err(format!("nodes: at most {MAX_NODES}, not {}", self.nodes.len()));
        }
        for (id, at) in &self.nodes {
            if id.is_empty() || id.chars().count() > MAX_ID || id.chars().any(char::is_control) {
                return Err(format!("nodes: an id has 1 to {MAX_ID} characters and no control characters"));
            }
            if ![at.x, at.y].iter().all(|v| v.is_finite() && v.abs() <= MAX_AT) {
                return Err(format!("nodes.{id}: x and y are numbers from -{MAX_AT} to {MAX_AT}"));
            }
        }
        Ok(())
    }

    pub fn from_body(body: &Value) -> Result<Self, String> {
        let layout: Self = serde_json::from_value(body.clone()).map_err(|e| format!("expected {{version: 1, nodes: {{id: {{x, y}}}}}}: {e}"))?;
        layout.check()?;
        Ok(layout)
    }
}

fn internal(e: std::io::Error) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the layout cannot be written: {e}"))
}

impl Runs {
    /// `name` is a checked workflow name, or `.map`.
    fn layout_path(&self, name: &str) -> PathBuf {
        self.dir.parent().unwrap_or(&self.dir).join("flows").join("layouts").join(format!("{name}.json"))
    }

    fn read_layout(&self, name: &str) -> Layout {
        let path = self.layout_path(name);
        let Ok(raw) = std::fs::read(&path) else { return Layout::default() };
        let read = serde_json::from_slice::<Value>(&raw).map_err(|e| e.to_string()).and_then(|v| Layout::from_body(&v));
        read.unwrap_or_else(|why| {
            tracing::warn!("the layout {} is not used: {why}", path.display());
            Layout::default()
        })
    }

    fn write_layout(&self, name: &str, body: &Value) -> Result<Layout, HttpError> {
        let layout = Layout::from_body(body).map_err(bad_request)?;
        let path = self.layout_path(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(internal)?;
        }
        let text = serde_json::to_vec_pretty(&layout).map_err(|e| internal(e.into()))?;
        kagent_core::atomic::write_with(&path, &text, kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(internal)?;
        Ok(layout)
    }

    /// GET `/api/workflows/:name/layout`.
    pub fn layout(&self, name: &str) -> Result<Layout, HttpError> {
        self.definition(name)?;
        Ok(self.read_layout(name))
    }

    /// PUT `/api/workflows/:name/layout`; also of a shipped workflow.
    pub fn put_layout(&self, name: &str, body: &Value) -> Result<Layout, HttpError> {
        check_name(name)?;
        let _guard = self.lock.lock().unwrap();
        self.definition(name)?;
        self.write_layout(name, body)
    }

    /// GET `/api/flows/:name/layout`.
    pub fn flow_layout(&self, name: &str) -> Result<Layout, HttpError> {
        self.flow(name)?;
        Ok(self.read_layout(name))
    }

    /// PUT `/api/flows/:name/layout`.
    pub fn put_flow_layout(&self, name: &str, body: &Value) -> Result<Layout, HttpError> {
        let _guard = self.lock.lock().unwrap();
        self.flow(name)?;
        self.write_layout(name, body)
    }

    pub fn map_layout(&self) -> Layout {
        self.read_layout(MAP)
    }

    pub fn put_map_layout(&self, body: &Value) -> Result<Layout, HttpError> {
        let _guard = self.lock.lock().unwrap();
        self.write_layout(MAP, body)
    }

    /// The workflow is gone, or a new one takes the name.
    pub(super) fn drop_layout(&self, name: &str) {
        let path = self.layout_path(name);
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("the layout {} cannot be removed: {e}", path.display());
            }
        }
    }

    /// A duplicate stands where its original does.
    pub(super) fn copy_layout(&self, from: &str, to: &str) {
        self.drop_layout(to);
        let layout = self.read_layout(from);
        if layout.nodes.is_empty() {
            return;
        }
        if let Err(HttpError(_, _, why)) = serde_json::to_value(&layout).map_err(|e| internal(e.into())).and_then(|v| self.write_layout(to, &v)) {
            tracing::warn!("the layout of '{from}' is not copied: {why}");
        }
    }
}

pub async fn get(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Json<Layout>> {
    Ok(Json(st.runs.layout(&name)?))
}

pub async fn put(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Layout>> {
    Ok(Json(st.runs.put_layout(&name, &body)?))
}

pub async fn flow_get(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Json<Layout>> {
    Ok(Json(st.runs.flow_layout(&name)?))
}

pub async fn flow_put(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Layout>> {
    Ok(Json(st.runs.put_flow_layout(&name, &body)?))
}

pub async fn map_get(State(st): State<Arc<AppState>>) -> Json<Layout> {
    Json(st.runs.map_layout())
}

pub async fn map_put(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Json<Layout>> {
    Ok(Json(st.runs.put_map_layout(&body)?))
}
