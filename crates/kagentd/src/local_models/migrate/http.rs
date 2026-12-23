//! The routes of a migration (local-models.md section 13D, api.md section 9.1). They sit only on the owner-token router (`server.rs`);
//! no agent route, MCP route, tool or setting reaches them.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::apply::ApplyReq;
use super::undo::UndoReq;
use super::super::http::http_error;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

#[derive(Deserialize, Default)]
pub struct PreviewQuery {
    /// The folder the owner typed; empty: the usual places.
    #[serde(default)]
    folder: Option<String>,
}

/// `GET /api/local-models/migrate?folder=`: the dry run; it reads only.
pub async fn preview(State(st): State<Arc<AppState>>, Query(q): Query<PreviewQuery>) -> ApiResult<Response> {
    let p = st.local_models.migrate_preview(q.folder.as_deref()).await;
    Ok((StatusCode::OK, Json(p)).into_response())
}

/// The owner's click: only these routes (and the tests) can make one, so no tool or other caller reaches apply or undo.
pub struct OwnerClick(());

#[cfg(test)]
pub(crate) fn test_click() -> OwnerClick {
    OwnerClick(())
}

/// The daemon's host: settings through the owner's settings path, KAgent's own files where the daemon keeps them.
pub struct AppHost(pub Arc<AppState>);

#[async_trait::async_trait]
impl super::apply::Host for AppHost {
    async fn write_settings(&self, patch: Value) -> Result<(), String> {
        crate::settings_apply::apply(&self.0, patch).await.map(|_| ()).map_err(|e| e.2)
    }

    fn settings_file(&self) -> PathBuf {
        crate::paths::Paths::resolve().settings()
    }

    fn providers_file(&self) -> PathBuf {
        crate::paths::Paths::resolve().providers()
    }
}

/// `POST /api/local-models/migrate {planId, copy, folder}`: 202 `{id}`.
pub async fn apply(State(st): State<Arc<AppState>>, Json(req): Json<ApplyReq>) -> ApiResult<Response> {
    let host = Arc::new(AppHost(st.clone()));
    let id = st.local_models.migrate_apply(OwnerClick(()), host, req).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `GET /api/local-models/migrate/runs`: every run, newest first.
pub async fn runs(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let lm = &st.local_models;
    let runs: Vec<Value> = lm.run_ids().iter().filter_map(|id| lm.run_view(id)).map(|r| json!(r)).collect();
    Ok((StatusCode::OK, Json(json!({"runs": runs}))).into_response())
}

/// `GET /api/local-models/migrate/{id}`.
pub async fn one(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = st.local_models.run_view(&id).ok_or_else(|| not_found("no such migration"))?;
    Ok((StatusCode::OK, Json(json!(run))).into_response())
}

/// `POST /api/local-models/migrate/{id}/cancel`: 204; 409 when it does not run.
pub async fn cancel(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.local_models.migrate_cancel(&id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/local-models/migrate/{id}/continue`: 202 `{id}`.
pub async fn resume(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let host = Arc::new(AppHost(st.clone()));
    let id = st.local_models.migrate_continue(OwnerClick(()), host, &id).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `POST /api/local-models/migrate/{id}/undo {deleteLastCopy}`: 202 `{id}`.
pub async fn undo(State(st): State<Arc<AppState>>, Path(id): Path<String>, body: axum::body::Bytes) -> ApiResult<Response> {
    let host = Arc::new(AppHost(st.clone()));
    let req: UndoReq = if body.is_empty() { UndoReq::default() } else { serde_json::from_slice(&body).map_err(|e| bad_request(format!("the body is not {{deleteLastCopy}}: {e}")))? };
    let id = st.local_models.migrate_undo(OwnerClick(()), host, &id, req).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `DELETE /api/local-models/migrate/{id}/backup`: 204.
pub async fn delete_backup(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.local_models.migrate_delete_backup(OwnerClick(()), &id).map_err(http_error)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
