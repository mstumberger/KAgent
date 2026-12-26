//! "Find duplicate model files" on the Disk page (models-folder.md section 7): start on the owner's click, poll, cancel. Owner token only
//! (`/api/disk/...`; an agent token is refused by the router, and the agent's own door has no such route). Read only: nothing here deletes
//! or links a file. It searches the models folder through the guard; a folder that is not ready is reported as skipped, not as an error.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::health::cleanup::dupes::Root;
use kagent_core::health::cleanup::dupes_state;
use serde_json::json;

use crate::AppState;

/// `GET /api/disk/model-dupes`: `{phase, totalBytes, doneBytes, filesTotal, filesDone, current, error, result}`; cheap enough to poll.
pub async fn get() -> Response {
    Json(dupes_state::status()).into_response()
}

/// `POST /api/disk/model-dupes` (no body): starts the search on a thread of its own, answers at once; 409 when one runs.
pub async fn post(State(st): State<Arc<AppState>>) -> Response {
    let root = match st.local_models.models_root() {
        Ok(r) => Root::Ready(r),
        Err(u) => Root::Unavailable { path: st.local_models.models_dir().display().to_string(), reason: u.to_string() },
    };
    match dupes_state::start(vec![root], true) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({"started": true}))).into_response(),
        Err(e) => (StatusCode::CONFLICT, Json(json!({"error": {"code": "conflict", "message": e}}))).into_response(),
    }
}

/// `DELETE /api/disk/model-dupes`: stop a running search; what it had found is kept.
pub async fn delete() -> Response {
    dupes_state::cancel();
    Json(dupes_state::status()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_status_is_data_only_and_idle_before_a_click() {
        let r = get().await;
        assert_eq!(r.status(), StatusCode::OK);
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["phase"], "idle");
        assert!(v["result"].is_null() && v["error"].is_null());
        // Nothing starts by itself: a cancel with no search running changes nothing.
        assert_eq!(delete().await.status(), StatusCode::OK);
    }
}
