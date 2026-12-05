//! The routes of the card "Weekly check" (health.md section 9.5, api.md section 14).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult, HttpError};
use crate::tasks::store::{TaskError, WEEKLY_HEALTH};
use crate::AppState;

/// `{weekly, task}`.
pub fn view(st: &AppState) -> Value {
    let weekly = st.settings.read().unwrap().health_config().weekly;
    let task = st.tasks.builtin(WEEKLY_HEALTH).map(|t| {
        json!({"id": t.id, "enabled": t.enabled, "nextRun": t.next_run, "lastRun": t.last_run, "lastStatus": t.last_status, "lastResult": t.last_result, "running": st.tasks.is_running(&t.id)})
    });
    let trend = st.tasks.data_dir().map(|d| kagent_core::health::history::History::load(&d.join(super::check::HISTORY_FILE)).trend()).unwrap_or_default();
    json!({"weekly": weekly, "task": task, "trend": trend})
}

pub async fn get(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(view(&st))
}

/// A patch of the keys of `weekly`; the settings validate it all or nothing, and the task follows.
pub async fn put(State(st): State<Arc<AppState>>, Json(patch): Json<Value>) -> ApiResult<Json<Value>> {
    if !patch.is_object() {
        return Err(bad_request("a patch of the weekly check's keys is an object"));
    }
    crate::settings_apply::apply(&st, json!({"health": {"weekly": patch}})).await?;
    Ok(Json(view(&st)))
}

pub async fn run(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let Some(task) = st.tasks.builtin(WEEKLY_HEALTH) else { return Err(HttpError(StatusCode::NOT_FOUND, "not_found", "the weekly check is not set up".into())) };
    match st.tasks.request_run(&task.id) {
        Ok(()) => Ok((StatusCode::ACCEPTED, Json(view(&st))).into_response()),
        Err(TaskError::Busy(why)) => Err(HttpError(StatusCode::CONFLICT, "conflict", why)),
        Err(e) => Err(bad_request(e.to_string())),
    }
}

/// The button of the notice: System -> Health check in the UI.
pub async fn open(State(st): State<Arc<AppState>>) -> Json<Value> {
    let shown = st.ui.command("show", json!({"view": "system", "session": "", "section": "health"}));
    Json(json!({"shown": shown}))
}
