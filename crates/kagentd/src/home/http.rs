//! The owner's routes of Home Assistant (home-assistant.md section 8). Owner token only: no agent route and no tool reaches them. No answer
//! ever holds the token.

use std::sync::Arc;

use axum::extract::State;
use axum::Json;
use serde::Deserialize;
use serde_json::Value;

use crate::server::{bad_request, ApiResult};
use crate::AppState;

/// `GET /api/home-assistant`.
pub async fn get(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.home.view().await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenBody {
    pub token: String,
}

/// `PUT /api/home-assistant/token {token}`: for the address now set.
pub async fn put_token(State(st): State<Arc<AppState>>, Json(body): Json<TokenBody>) -> ApiResult<Json<Value>> {
    st.home.set_token(&body.token).await.map_err(bad_request)?;
    Ok(Json(st.home.view().await))
}

/// `DELETE /api/home-assistant/token`.
pub async fn delete_token(State(st): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    st.home.clear_token().await.map_err(bad_request)?;
    Ok(Json(st.home.view().await))
}

/// `POST /api/home-assistant/test`: the API, the version, the number of entities. Never the token.
pub async fn test(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.home.test().await)
}
