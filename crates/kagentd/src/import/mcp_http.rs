//! The routes of the MCP step (import.md section 8, api.md section 14). The owner's token only: an agent token is 403 by the guard of
//! `/api`, and the `settings` tool cannot reach them.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::mcp::{prepare, scan, scan_view, view, Choice};
use super::sources::Sources;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

/// `GET /api/import/mcp`: what the other agents' files hold. Reads files, connects to nothing.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let home = Sources::home().home;
    let mcp = st.mcp.clone();
    let out = tokio::task::spawn_blocking(move || scan_view(&home, &mcp)).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(out).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostBody {
    pub key: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub local: Option<bool>,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub confirm: bool,
}

/// `POST /api/import/mcp`: the entry checked with the owner's choices; with `confirm` it is added (one server, every tool off).
pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: PostBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{key, name?, local?, values?, confirm?}}: {e}")))?;
    let home = Sources::home().home;
    let key = b.key.clone();
    let found = tokio::task::spawn_blocking(move || scan(&home).found.into_iter().find(|f| f.key == key))
        .await
        .map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .ok_or_else(|| not_found("that server is not in the other agent's files any more"))?;
    let choice = Choice { name: b.name, local: b.local, values: b.values };
    let p = prepare(&found, &st.mcp, &choice).map_err(bad_request)?;
    if !b.confirm {
        return Ok(Json(view(&found, &p)).into_response());
    }
    let added = st.mcp.add_checked(vec![p]).await.map_err(|e| bad_request(st.mcp.redact(&e)))?;
    Ok(Json(json!({"added": added, "view": st.mcp.view()})).into_response())
}
