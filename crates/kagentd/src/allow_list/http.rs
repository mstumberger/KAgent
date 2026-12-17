//! The owner's routes of the allow list (allow-list.md section 6). They sit under `/api`, behind the daemon's own
//! bearer token (`server::guard_api`): an agent token gets 403 there. No route of `/api/agent/*` reaches the store.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::AllowStore;
use kagent_core::allowlist::EntryInput;

fn refused(why: String) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error": {"code": "refused", "message": why}}))).into_response()
}

fn input(body: Value) -> Result<EntryInput, Box<Response>> {
    serde_json::from_value(body).map_err(|e| Box::new(refused(format!("not an entry: {e}"))))
}

async fn list(State(s): State<Arc<AllowStore>>) -> Response {
    Json(s.view()).into_response()
}

async fn add(State(s): State<Arc<AllowStore>>, Json(body): Json<Value>) -> Response {
    let i = match input(body) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    match s.add(&i) {
        Ok(e) => Json(e).into_response(),
        Err(why) => refused(why),
    }
}

async fn edit(State(s): State<Arc<AllowStore>>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let i = match input(body) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    match s.edit(&id, &i) {
        Ok(e) => Json(e).into_response(),
        Err(why) => refused(why),
    }
}

async fn remove(State(s): State<Arc<AllowStore>>, Path(id): Path<String>) -> Response {
    match s.remove(&id) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(why) => (StatusCode::NOT_FOUND, Json(json!({"error": {"code": "not_found", "message": why}}))).into_response(),
    }
}

async fn check(State(s): State<Arc<AllowStore>>, Json(body): Json<Value>) -> Response {
    let command = body.get("command").and_then(Value::as_str).unwrap_or("");
    Json(s.check(command)).into_response()
}

/// The routes, relative to `/api`; the caller puts them behind `guard_api`.
pub fn routes<S: Clone + Send + Sync + 'static>(store: Arc<AllowStore>) -> Router<S> {
    Router::new()
        .route("/allow-list", get(list).post(add))
        .route("/allow-list/check", post(check))
        .route("/allow-list/{id}", put(edit).delete(remove))
        .with_state(store)
}
