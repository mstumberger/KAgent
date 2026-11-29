//! The routes of Settings -> MCP servers (mcp-client.md section 7, api.md section 14). The owner's page only: nothing here is a
//! tool, and the `settings` tool cannot reach it.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::config::ServerConfig;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddBody {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// `NAME: value`; the values are kept apart from the file that lists the servers.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServerBody {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolBody {
    pub enabled: Option<bool>,
    pub read_only: Option<bool>,
}

pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.mcp.view()).into_response())
}

pub async fn add(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: AddBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{name, command, args?, env?, cwd?}}: {e}")))?;
    let cfg = ServerConfig { name: b.name, command: b.command.trim().to_string(), args: b.args, env: b.env.keys().cloned().collect(), cwd: b.cwd.trim().to_string(), enabled: true, tools: BTreeMap::new() };
    st.mcp.add(cfg, b.env).await.map_err(bad_request)?;
    Ok((StatusCode::CREATED, Json(st.mcp.view())).into_response())
}

pub async fn put_server(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: ServerBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{enabled}}: {e}")))?;
    if st.mcp.server_config(&name).is_none() {
        return Err(not_found(format!("no MCP server '{name}'")));
    }
    st.mcp.set_enabled(&name, b.enabled).await.map_err(bad_request)?;
    Ok(Json(st.mcp.view()).into_response())
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    st.mcp.remove(&name).await.map_err(not_found)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn restart(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    if st.mcp.server_config(&name).is_none() {
        return Err(not_found(format!("no MCP server '{name}'")));
    }
    let result = st.mcp.restart(&name).await;
    Ok(Json(json!({"ok": result.is_ok(), "error": result.err().map(|e| st.mcp.redact(&e)), "view": st.mcp.view()})).into_response())
}

pub async fn put_tool(State(st): State<Arc<AppState>>, Path((name, tool)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: ToolBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{enabled?, readOnly?}}: {e}")))?;
    st.mcp.set_tool(&name, &tool, b.enabled, b.read_only).map_err(bad_request)?;
    Ok(Json(st.mcp.view()).into_response())
}
