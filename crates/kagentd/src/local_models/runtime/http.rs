//! The routes of the llama.cpp setup (local-models.md section 13F.9, api.md). They sit only on the owner-token router (`server.rs`);
//! no agent route, MCP route, tool or setting reaches them (the route walk and `tests_apply.rs` pin it).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use super::apply::ApplyReq;
use super::SetupHost;
use crate::local_models::http::http_error;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

/// The owner's click: only the routes below (and the tests) can make one, so no tool or other caller reaches apply, rollback or remove.
pub struct SetupClick(());

#[cfg(test)]
pub(crate) fn test_click() -> SetupClick {
    SetupClick(())
}

/// The daemon lends the owner's settings path for the one setting the owner ticked.
pub struct AppHost(pub Arc<AppState>);

#[async_trait::async_trait]
impl SetupHost for AppHost {
    async fn set_router_at_start(&self) -> Result<(), String> {
        crate::settings_apply::apply(&self.0, json!({"models": {"routerAtStart": true}})).await.map(|_| ()).map_err(|e| e.2)
    }
}

/// `GET /api/local-models/runtime`: the machine, the choice, the installed build and the foreign servers. Reads only.
pub async fn runtime(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok((StatusCode::OK, Json(st.local_models.runtime_view().await)).into_response())
}

#[derive(Deserialize, Default)]
pub struct TagQuery {
    #[serde(default)]
    tag: Option<String>,
}

/// `GET /api/local-models/runtime/setup?tag=`: the dry run (the pinned build, a tag, or `newest`). Changes nothing.
pub async fn dry_run(State(st): State<Arc<AppState>>, Query(q): Query<TagQuery>) -> ApiResult<Response> {
    let plan = st.local_models.setup_dry_run(q.tag.as_deref()).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(plan)).into_response())
}

/// `POST /api/local-models/runtime/setup {planId, routerAtStart}`: 202; 409 when the plan changed or a setup runs.
pub async fn apply(State(st): State<Arc<AppState>>, body: axum::body::Bytes) -> ApiResult<Response> {
    let req: ApplyReq = serde_json::from_slice(&body).map_err(|e| bad_request(format!("the body is {{planId, routerAtStart}} and nothing else: {e}")))?;
    st.local_models.setup_apply(SetupClick(()), Arc::new(AppHost(st.clone())), req).await.map_err(http_error)?;
    Ok(StatusCode::ACCEPTED.into_response())
}

/// `POST /api/local-models/runtime/rollback`: 200 with the build that is active now.
pub async fn rollback(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let v = st.local_models.setup_rollback(SetupClick(())).await.map_err(http_error)?;
    Ok((StatusCode::OK, Json(v)).into_response())
}

/// `DELETE /api/local-models/runtime`: 204; KAgent's router stops, its builds go.
pub async fn remove(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    st.local_models.setup_remove(SetupClick(())).await.map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
