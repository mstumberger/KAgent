//! `GET /api/project-rules/view?folder=` (routes.md section 12.8). The rule itself is written with `PUT /api/settings` (owner only).

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::Json;

use super::Policy;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

pub async fn view(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let wanted = q.get("folder").map(|f| f.trim()).filter(|f| f.starts_with('/')).ok_or_else(|| bad_request("folder: an absolute folder".to_string()))?;
    let folder = kagent_providers::project_rule::canonical(wanted).to_string_lossy().to_string();
    let policy = Policy { settings: st.settings.clone(), providers: st.providers.clone() };
    let coders = st.agent.coder_launcher().map(|l| l.profiles()).unwrap_or_default();
    let defs: Vec<_> = st.runs.workflows().0.into_iter().map(|(d, _)| d).collect();
    Ok(Json(super::view::view(&policy, Some((&st.runs.engine, defs)), &coders, &folder)).into_response())
}
