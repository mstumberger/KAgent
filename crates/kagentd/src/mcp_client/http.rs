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

use super::config::{Auth, Kind, ServerConfig, ServerSecrets};
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

/// The body of an add (and of a test): a program on this machine, or a server at an address.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddBody {
    pub name: String,
    /// `stdio`, `http` (`sse` and `streamable-http` are read as `http`); without it the body says: a `url` is an address.
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// `NAME: value`; the values are kept apart from the file that lists the servers.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub url: String,
    /// `Name: value`: the names go to `mcp.json`, the values to `mcp.secret`.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub local: bool,
    /// `oauth`: the server is signed in to (mcp-client.md section 9); `headers` or nothing: section 8.
    #[serde(default)]
    pub auth: Option<String>,
}

impl AddBody {
    /// The entry and its values, as `Mcp::add` takes them.
    pub fn into_entry(self) -> Result<(ServerConfig, ServerSecrets), String> {
        let kind = match self.kind.as_deref() {
            Some("stdio") => Kind::Stdio,
            Some("http" | "sse" | "streamable-http") => Kind::Http,
            Some(other) => return Err(format!("type is stdio or http, not '{}'", other.chars().take(20).collect::<String>())),
            None if !self.url.is_empty() => Kind::Http,
            None => Kind::Stdio,
        };
        let auth = match self.auth.as_deref() {
            None | Some("headers") => Auth::Headers,
            Some("oauth") => Auth::Oauth,
            Some(other) => return Err(format!("auth is headers or oauth, not '{}'", other.chars().take(20).collect::<String>())),
        };
        let cfg = ServerConfig {
            name: self.name,
            kind,
            command: self.command.trim().to_string(),
            args: self.args,
            env: self.env.keys().cloned().collect(),
            cwd: self.cwd.trim().to_string(),
            url: self.url.trim().to_string(),
            headers: self.headers.keys().cloned().collect(),
            local: self.local,
            auth,
            enabled: true,
            tools: BTreeMap::new(),
        };
        Ok((cfg, ServerSecrets { env: self.env, headers: self.headers }))
    }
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
    let b: AddBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{name, command, args?, env?, cwd?}} or {{name, url, headers?, local?, auth?}}: {e}")))?;
    let (cfg, values) = b.into_entry().map_err(bad_request)?;
    st.mcp.add(cfg, values).await.map_err(|e| bad_request(st.mcp.redact(&e)))?;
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
