//! The routes of servers at an address (mcp-client.md section 8, api.md section 14): Test, Paste, and the bulk switch of tools. Owner
//! token only, like every `/api` route (an agent token is 403 there).

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::AddBody;
use super::ops::Enable;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

pub async fn test(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let saved_only = body.as_object().is_some_and(|o| o.len() == 1 && o.contains_key("name"));
    let (cfg, headers) = if saved_only {
        let name = body["name"].as_str().unwrap_or_default();
        let cfg = st.mcp.server_config(name).ok_or_else(|| not_found(format!("no MCP server '{name}'")))?;
        let headers = st.mcp.header_values(name);
        (cfg, headers)
    } else {
        let b: AddBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{name}} of a saved server, or an entry like an add: {e}")))?;
        let (cfg, secrets) = b.into_entry().map_err(bad_request)?;
        (cfg, secrets.headers)
    };
    let answer = match st.mcp.test(&cfg, &headers).await {
        Ok(r) => json!({"ok": true, "error": null, "transport": r.transport, "serverName": r.server_name, "serverVersion": r.server_version, "tools": r.tools}),
        Err(e) => json!({"ok": false, "error": st.mcp.redact(&e)}),
    };
    Ok(Json(answer).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasteBody {
    pub text: String,
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub rename: BTreeMap<String, String>,
}

pub async fn paste(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: PasteBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{text, confirm?, rename?}}: {e}")))?;
    if !b.confirm {
        let servers = st.mcp.paste_preview(&b.text, &b.rename).map_err(bad_request)?;
        return Ok(Json(st.mcp.paste_view(&servers)).into_response());
    }
    let added = st.mcp.paste_confirm(&b.text, &b.rename).await.map_err(|e| bad_request(st.mcp.redact(&e)))?;
    Ok(Json(json!({"added": added, "view": st.mcp.view()})).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BulkBody {
    pub enable: Option<Value>,
    #[serde(default)]
    pub disable: Vec<String>,
    #[serde(default)]
    pub dry_run: bool,
}

pub async fn bulk(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: BulkBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{enable?, disable?, dryRun?}}: {e}")))?;
    if st.mcp.server_config(&name).is_none() {
        return Err(not_found(format!("no MCP server '{name}'")));
    }
    let enable = b.enable.as_ref().map(Enable::from_value).transpose().map_err(bad_request)?;
    let changed = st.mcp.bulk_tools(&name, enable.as_ref(), &b.disable, b.dry_run).map_err(bad_request)?;
    Ok(Json(json!({"changed": changed, "view": st.mcp.view()})).into_response())
}
