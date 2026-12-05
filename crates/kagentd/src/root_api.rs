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

/// GET /api/root: the helper installed or not, what it says about itself, the root shell's switch, and the commands the
/// owner runs as root (printed, never run by KAgent; api.md section 29).
pub async fn get_root(State(st): State<Arc<AppState>>) -> Response {
    let ctx = helper_ctx(&st);
    let helper = st.services.priv_client.status();
    let state = kagent_core::tools::privinfo::helper_state(&ctx).await;
    let root_shell = match state.root_shell() {
        Some(true) => "on",
        Some(false) => "off",
        None => "unknown",
    };
    let note = match &state {
        kagent_core::tools::privinfo::HelperState::Unknown(why) => why.clone(),
        s if s.older() => "the installed helper is older than this KAgent: reinstall it".into(),
        _ => String::new(),
    };
    let repo = repo_dir();
    Json(json!({
        "helper": helper,
        "privilege": ctx.privilege,
        "info": state.to_json(),
        "expectedApi": kagent_core::tools::privinfo::EXPECTED_API,
        "daemonVersion": st.version,
        "older": state.older(),
        "rootShell": root_shell,
        "note": note,
        "commands": kagent_core::tools::privinfo::owner_commands(&repo),
    }))
    .into_response()
}

/// The source tree the commands start in: the folder two levels above the daemon's binary (`target/release/kagentd`),
/// when it is one; otherwise a placeholder the owner replaces.
fn repo_dir() -> String {
    let exe = std::env::current_exe().ok();
    exe.as_deref()
        .and_then(|p| p.parent()?.parent()?.parent())
        .filter(|d| d.join("Cargo.toml").is_file() && d.join("crates/kagent-priv").is_dir())
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "<the KAgent source folder>".into())
}
