//! The read routes of the network guard (docs/specs/network-guard.md section 12): `GET /api/netguard...`. They are relative to
//! `/api` and the caller puts them behind `server::guard_api`: no bearer token, no answer, and an agent token (`at_...`) is refused
//! there (S-30). Nothing here changes the router.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use super::{conns, view};
use crate::net::Net;

type Q = Query<HashMap<String, String>>;

fn answer(r: Result<Value, String>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(m) => (StatusCode::BAD_GATEWAY, Json(json!({"error": {"code": "router", "message": m}}))).into_response(),
    }
}

async fn overview(State(n): State<Arc<Net>>) -> Response {
    Json(view::overview(&n).await).into_response()
}

async fn devices(State(n): State<Arc<Net>>) -> Response {
    Json(view::devices(&n)).into_response()
}

async fn connections(State(n): State<Arc<Net>>, Query(q): Q) -> Response {
    answer(view::connections(&n, q.get("device").map(String::as_str), conns::TIMEOUT).await)
}

async fn rates(State(n): State<Arc<Net>>) -> Response {
    answer(view::rates(&n).await)
}

async fn names(State(n): State<Arc<Net>>, Query(q): Q) -> Response {
    match view::names(&n, q.get("addr").map(String::as_str).unwrap_or("")) {
        Ok(v) => Json(v).into_response(),
        Err(m) => (StatusCode::BAD_REQUEST, Json(json!({"error": {"code": "bad_request", "message": m}}))).into_response(),
    }
}

async fn blocks(State(n): State<Arc<Net>>) -> Response {
    Json(view::blocks(&n)).into_response()
}

async fn lists(State(n): State<Arc<Net>>) -> Response {
    Json(view::lists(&n)).into_response()
}

/// A device's DNS questions from the sessions the owner ran (section 23.5).
async fn dns(State(n): State<Arc<Net>>, Query(q): Q) -> Response {
    let minutes = q.get("minutes").and_then(|m| m.parse::<i64>().ok()).unwrap_or(60);
    match n.dns_rows(q.get("device").map(String::as_str).unwrap_or(""), minutes) {
        Ok(v) => Json(v).into_response(),
        Err(m) => (StatusCode::BAD_REQUEST, Json(json!({"error": {"code": "bad_request", "message": m}}))).into_response(),
    }
}

/// The routes, relative to `/api`. (The mutating routes are `http_owner`.)
pub fn routes<S: Clone + Send + Sync + 'static>(net: Arc<Net>) -> Router<S> {
    Router::new()
        .route("/netguard", get(overview))
        .route("/netguard/devices", get(devices))
        .route("/netguard/connections", get(connections))
        .route("/netguard/rates", get(rates))
        .route("/netguard/names", get(names))
        .route("/netguard/blocks", get(blocks))
        .route("/netguard/lists", get(lists))
        .route("/netguard/dns", get(dns))
        .with_state(net)
}
