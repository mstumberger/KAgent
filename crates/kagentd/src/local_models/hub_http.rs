//! The routes of the Hub (local-models.md section 10): search, the dialog of a repository, and the token.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::http::http_error;
use super::hub::search::Sort;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

#[derive(Deserialize, Default)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
}

/// `GET /api/local-models/hub/search?q=&sort=downloads|recent&cursor=`.
pub async fn search(State(st): State<Arc<AppState>>, Query(q): Query<SearchQuery>) -> ApiResult<Response> {
    let v = st.local_models.hub_search(&q.q, Sort::parse(q.sort.as_deref()), q.cursor.as_deref()).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(v)).into_response())
}

#[derive(Deserialize, Default)]
pub struct RepoQuery {
    #[serde(default)]
    id: String,
    #[serde(default)]
    offload: Option<String>,
}

/// `GET /api/local-models/hub/repo?id=author/repo[&offload=1]`.
pub async fn repo(State(st): State<Arc<AppState>>, Query(q): Query<RepoQuery>) -> ApiResult<Response> {
    let offload = matches!(q.offload.as_deref(), Some("1" | "true"));
    let v = st.local_models.hub_repo_view(&q.id, offload).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(v)).into_response())
}

/// `GET /api/local-models/hub/token` -> `{set}`; the token itself is never returned.
pub async fn token_state(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(json!({"set": st.local_models.hub.token().await.is_some()}))).into_response())
}

/// `PUT /api/local-models/hub/token {token}`.
pub async fn token_set(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let token = body.get("token").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if token.len() < 8 || token.len() > 300 || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad_request("that does not look like a Hugging Face token (it starts with hf_ and has no spaces)"));
    }
    st.local_models.hub.set_token(token).await.map_err(|_| bad_request("the token could not be stored (is the keyring available?)"))?;
    Ok((StatusCode::OK, Json(json!({"set": true}))).into_response())
}

/// `DELETE /api/local-models/hub/token`.
pub async fn token_clear(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let _ = st.local_models.hub.clear_token().await;
    Ok(StatusCode::NO_CONTENT.into_response())
}
