//! The routes of the local speech engines (local-speech.md section 5), in the API table of `server.rs`: the owner's bearer token only.
//! They are the only door to a download or a removal: no tool, agent token, bot or voice reaches them.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::local_models::http::http_error;
use crate::server::{ApiResult, HttpError};
use crate::AppState;

fn engines(st: &AppState) -> ApiResult<&Arc<super::LocalSpeech>> {
    st.speech.local().ok_or_else(|| HttpError(axum::http::StatusCode::SERVICE_UNAVAILABLE, "not_ready", "local speech is not ready yet".into()))
}

/// `GET /api/voice/local`.
pub async fn view(State(st): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    Ok(Json(engines(&st)?.view_now().await))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstallBody {
    pub choice: String,
    /// The owner ticked "I have read the licences": checked here, not only on the page.
    #[serde(default)]
    pub licence_accepted: bool,
}

/// `POST /api/voice/local/{engine}/install {choice, licenceAccepted}`: 202 with the view; the files come down in the background.
pub async fn install(State(st): State<Arc<AppState>>, Path(engine): Path<String>, Json(body): Json<InstallBody>) -> ApiResult<(StatusCode, Json<Value>)> {
    let local = engines(&st)?;
    local.install(&engine, body.choice.trim(), body.licence_accepted).await.map_err(http_error)?;
    Ok((StatusCode::ACCEPTED, Json(local.view_now().await)))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveQuery {
    /// The owner ticked "also forget the recorded fingerprint" (default off): a later Install then takes another file.
    #[serde(default)]
    pub forget_fingerprint: bool,
}

/// `DELETE /api/voice/local/{engine}/{choice}[?forgetFingerprint=true]`: the files Install put there are deleted; `{freedBytes, ...view}`.
pub async fn remove(State(st): State<Arc<AppState>>, Path((engine, choice)): Path<(String, String)>, Query(q): Query<RemoveQuery>) -> ApiResult<Json<Value>> {
    let local = engines(&st)?;
    let freed = local.remove(&engine, &choice, q.forget_fingerprint).map_err(http_error)?;
    let mut v = local.view_now().await;
    v["freedBytes"] = json!(freed);
    Ok(Json(v))
}
