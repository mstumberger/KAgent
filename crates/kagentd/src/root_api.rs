//! The root helper's routes of the owner (api.md section 29, priv-ops.md section 6.6):
//! Stop of a running update or upgrade.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::AppState;

/// A context for one helper call of the owner's page.
pub fn helper_ctx(st: &AppState) -> kagent_core::tool::ToolContext {
    let mut ctx = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(15), 64 * 1024);
    ctx.privilege = st.settings.read().unwrap().privilege_method();
    ctx.services = Some(st.services.clone());
    ctx
}

/// POST /api/package/stop: the helper's `package_stop` answer. It stops only while nothing is being installed.
pub async fn post_package_stop(State(st): State<Arc<AppState>>) -> Response {
    let ctx = helper_ctx(&st);
    match kagent_core::tools::privstream::stop_package(&ctx).await {
        Ok(r) => Json(json!({"ok": r.ok, "message": r.after.or(r.message).unwrap_or_default()})).into_response(),
        Err(e) => Json(json!({"ok": false, "message": format!("{e:#}")})).into_response(),
    }
}
