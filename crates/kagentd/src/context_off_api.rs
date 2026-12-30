//! `GET` and `PUT /api/sessions/:id/context/off` (context.md section 10, api.md section 6): what the owner leaves out of one
//! conversation. This route is the owner's one way to change `SessionMeta.contextOff`; no tool and no agent route reaches it.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::left_out::LeftOutError;
use kagent_core::agent::Agent;
use kagent_core::session::context_off::{ContextOff, ContextOffBody};
use kagent_core::tools::{group_of, is_mcp, MCP_PREFIX};
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

/// What can be named: every registered tool, the MCP servers, the skills and the memories.
#[derive(Default)]
pub struct Known {
    pub tools: BTreeSet<String>,
    pub servers: BTreeSet<String>,
    pub skills: BTreeSet<String>,
    pub memories: BTreeSet<String>,
}

/// The body as a `ContextOff`, every name of it either known or already saved: a removed server does not block the next change.
pub fn checked(body: Value, saved: &ContextOff, known: &Known) -> Result<ContextOff, String> {
    let off: ContextOff = serde_json::from_value::<ContextOffBody>(body).map_err(|e| format!("expected {{toolGroups, mcpServers, tools, skills, memories}} as lists of names: {e}"))?.into();
    let groups: BTreeSet<&str> = known.tools.iter().filter(|t| !is_mcp(t)).map(|t| group_of(t)).collect();
    let server_of = |name: &String| known.servers.contains(name) || known.tools.iter().any(|t| is_mcp(t) && group_of(t).strip_prefix(MCP_PREFIX) == Some(name.as_str()));
    let unknown = |what: &str, name: &String| Err(format!("unknown {what} '{name}'"));
    if let Some(name) = off.tool_groups.iter().find(|n| !saved.tool_groups.contains(n) && !groups.contains(n.as_str())) {
        return unknown("tool group", name);
    }
    if let Some(name) = off.mcp_servers.iter().find(|n| !saved.mcp_servers.contains(n) && !server_of(n)) {
        return unknown("MCP server", name);
    }
    if let Some(name) = off.tools.iter().find(|n| !saved.tools.contains(n) && !known.tools.contains(*n)) {
        return unknown("tool", name);
    }
    if let Some(name) = off.skills.iter().find(|n| !saved.skills.contains(n) && !known.skills.contains(*n)) {
        return unknown("skill", name);
    }
    if let Some(name) = off.memories.iter().find(|n| !saved.memories.contains(n) && !known.memories.contains(*n)) {
        return unknown("memory", name);
    }
    Ok(off)
}

/// All five lists, also the empty ones: what `GET` and `PUT` answer.
fn view(off: &ContextOff) -> Value {
    json!({ "toolGroups": off.tool_groups, "mcpServers": off.mcp_servers, "tools": off.tools, "skills": off.skills, "memories": off.memories })
}

async fn saved(agent: &Agent, id: &str) -> Result<ContextOff, HttpError> {
    let meta = agent.store().meta(id).await.map_err(|_| HttpError(StatusCode::NOT_FOUND, "not_found", format!("session {id} not found")))?;
    // This field changes by this route alone, which saves it at once: the file is current.
    Ok(meta.context_off.unwrap_or_default())
}

fn http_error(e: LeftOutError) -> HttpError {
    match e {
        LeftOutError::Protected(why) => bad_request(why),
        LeftOutError::Running => HttpError(StatusCode::CONFLICT, "conflict", LeftOutError::Running.to_string()),
        LeftOutError::Failed(e) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")),
    }
}

/// The work of `PUT`, tested without a server.
pub async fn replace(agent: &Arc<Agent>, id: &str, body: Value, known: &Known) -> Result<Value, HttpError> {
    let before = saved(agent, id).await?;
    let off = checked(body, &before, known).map_err(bad_request)?;
    let meta = agent.set_context_off(id, &off).await.map_err(http_error)?;
    Ok(view(&meta.context_off.unwrap_or_default()))
}

/// `asked`: the body, whose server names are looked up among the configured ones (one switched off or not started has no tools).
fn known(st: &AppState, asked: &Value) -> Known {
    let tools: BTreeSet<String> = st.agent.tools().contracts().into_iter().map(|c| c.name).collect();
    let asked = asked.get("mcpServers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    // The code graph is the daemon's own server, one process per project.
    let servers = asked.filter(|name| *name == "code-graph" || st.mcp.server_config(name).is_some()).map(str::to_string).collect();
    let skills = st.skills.installed().into_iter().map(|s| s.name).collect();
    let memories = st.memory.all().into_iter().map(|m| m.name).collect();
    Known { tools, servers, skills, memories }
}

pub async fn get_off(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let off = saved(&st.agent, &id).await?;
    Ok((StatusCode::OK, Json(view(&off))).into_response())
}

pub async fn put_off(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let known = known(&st, &body);
    Ok((StatusCode::OK, Json(replace(&st.agent, &id, body, &known).await?)).into_response())
}

#[cfg(test)]
mod tests;
