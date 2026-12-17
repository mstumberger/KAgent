//! The owner's routes of the network guard (docs/specs/network-guard.md section 21.1): block, quarantine, undo, lists, device names,
//! pause, and the addresses an alert is about. They are relative to `/api` and the caller puts them behind `server::guard_api`: no
//! bearer token, no answer, and an agent token is refused there (S-30). Every router change goes through `actions`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::actions::{self, Done, Who};
use super::owner::{self, ListError};
use super::{lockdown, quarantine, BlockRequest, BLOCK_LIST, QUARANTINE_LIST};
use crate::net::Net;

fn fail(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": {"code": code, "message": message}}))).into_response()
}

/// A refusal is the owner's answer to read (400); a router that could not be read or did not answer is said so (502).
fn refused(why: &str) -> Response {
    if why.contains("could not read") || why.contains("could not be read") || why.contains("did not answer") || why.contains("not configured") {
        fail(StatusCode::BAD_GATEWAY, "router", why)
    } else {
        fail(StatusCode::BAD_REQUEST, "refused", why)
    }
}

/// `Err` is the sentence of a 400.
fn request(body: &Value) -> Result<BlockRequest, &'static str> {
    let minutes = match body.get("minutes") {
        None | Some(Value::Null) => None,
        Some(m) => Some(m.as_i64().ok_or("minutes must be a whole number")?),
    };
    let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(BlockRequest { address: text("target"), minutes, timeout: None, reason: text("reason"), alert_id: Some(text("alertId")).filter(|a| !a.is_empty()) })
}

async fn done(net: &Net, d: Done, list: &str) -> Response {
    if !d.ok {
        return fail(StatusCode::BAD_GATEWAY, "router", &d.text);
    }
    Json(json!({"ok": true, "blockId": d.block_id, "until": d.until, "text": d.text, "containment": owner::containment(net, list).await})).into_response()
}

async fn block(State(n): State<Arc<Net>>, Json(body): Json<Value>) -> Response {
    let req = match request(&body) {
        Ok(r) => r,
        Err(why) => return fail(StatusCode::BAD_REQUEST, "bad_request", why),
    };
    if body.get("dryRun").and_then(Value::as_bool) == Some(true) {
        return match owner::dry_block(&n, &req).await {
            Ok(v) => Json(v).into_response(),
            Err(why) => refused(&why),
        };
    }
    match actions::block(&n, &req, &Who::owner()).await {
        Ok(d) => done(&n, d, BLOCK_LIST).await,
        Err(why) => refused(&why),
    }
}

async fn quarantine_route(State(n): State<Arc<Net>>, Json(body): Json<Value>) -> Response {
    let mut req = match request(&body) {
        Ok(r) => r,
        Err(why) => return fail(StatusCode::BAD_REQUEST, "bad_request", why),
    };
    let device = body.get("device").and_then(Value::as_str).unwrap_or("").to_string();
    req.address = device.clone();
    if body.get("dryRun").and_then(Value::as_bool) == Some(true) {
        return match owner::dry_quarantine(&n, &device, &req).await {
            Ok(v) => Json(v).into_response(),
            Err(why) => refused(&why),
        };
    }
    match quarantine::quarantine(&n, &device, &req, &Who::owner()).await {
        Ok(d) => done(&n, d, QUARANTINE_LIST).await,
        Err(why) => refused(&why),
    }
}

async fn undo(State(n): State<Arc<Net>>, Path(id): Path<String>) -> Response {
    match actions::undo_row(&n, &id, &Who::owner()).await {
        Ok(d) if d.ok => Json(json!({"ok": true, "removed": d.removed, "text": d.text})).into_response(),
        Ok(d) => fail(StatusCode::BAD_GATEWAY, "router", &d.text),
        Err(why) => refused(&why),
    }
}

fn list_error(e: ListError) -> Response {
    match e {
        ListError::Refused(why) => refused(&why),
        ListError::UnblockFirst(targets) => (
            StatusCode::CONFLICT,
            Json(json!({"error": {"code": "unblock_first", "message": format!("{} has an active block or quarantine: unblock it first, then change the list", targets.join(", ")), "targets": targets}})),
        )
            .into_response(),
    }
}

async fn list_add(State(n): State<Arc<Net>>, Path(kind): Path<String>, Json(body): Json<Value>) -> Response {
    let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match owner::list_add(&n, &kind, &text("value"), &text("note")) {
        Ok(v) => Json(json!({"ok": true, "value": v})).into_response(),
        Err(e) => list_error(e),
    }
}

async fn list_remove(State(n): State<Arc<Net>>, Path(kind): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>) -> Response {
    match owner::list_remove(&n, &kind, q.get("value").map(String::as_str).unwrap_or("")) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => list_error(e),
    }
}

async fn list_replace(State(n): State<Arc<Net>>, Path(kind): Path<String>, Json(body): Json<Value>) -> Response {
    let values: Vec<(String, String)> = body.get("values").and_then(Value::as_array).into_iter().flatten().map(|v| (v.get("value").and_then(Value::as_str).unwrap_or("").to_string(), v.get("note").and_then(Value::as_str).unwrap_or("").to_string())).collect();
    match owner::list_replace(&n, &kind, &values) {
        Ok(count) => Json(json!({"ok": true, "count": count})).into_response(),
        Err(e) => list_error(e),
    }
}

async fn name(State(n): State<Arc<Net>>, Path(mac): Path<String>, Json(body): Json<Value>) -> Response {
    match owner::name_device(&n, &mac, body.get("name").and_then(Value::as_str).unwrap_or("")) {
        Ok(name) => Json(json!({"ok": true, "name": name})).into_response(),
        Err(why) => fail(StatusCode::BAD_REQUEST, "bad_request", &why),
    }
}

async fn pause(State(n): State<Arc<Net>>, Json(body): Json<Value>) -> Response {
    match owner::pause(&n, body.get("minutes").and_then(Value::as_i64).unwrap_or(0)) {
        Ok(until) => Json(json!({"ok": true, "pauseUntil": Some(until).filter(|u| *u > 0)})).into_response(),
        Err(why) => fail(StatusCode::BAD_REQUEST, "bad_request", &why),
    }
}

async fn unpause(State(n): State<Arc<Net>>) -> Response {
    match owner::pause(&n, 0) {
        Ok(_) => Json(json!({"ok": true, "pauseUntil": null})).into_response(),
        Err(why) => fail(StatusCode::BAD_REQUEST, "bad_request", &why),
    }
}

async fn targets(State(n): State<Arc<Net>>, Path(id): Path<String>) -> Response {
    match owner::alert_targets(&n, &id) {
        Some(v) => Json(v).into_response(),
        None => fail(StatusCode::NOT_FOUND, "not_found", "no such alert"),
    }
}

/// `minutes` of a body: absent or null is none; anything but a whole number is the
/// message of a 400.
fn whole_minutes(body: &Value) -> Result<Option<i64>, &'static str> {
    match body.get("minutes") {
        None | Some(Value::Null) => Ok(None),
        Some(m) => m.as_i64().map(Some).ok_or("minutes must be a whole number"),
    }
}

async fn lockdown_status(State(n): State<Arc<Net>>) -> Response {
    Json(lockdown::status(&n).await).into_response()
}

/// The owner's Lockdown card (section 22.4): the only way to start one.
async fn lockdown_start(State(n): State<Arc<Net>>, body: Option<Json<Value>>) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or(Value::Null);
    let minutes = match whole_minutes(&body) {
        Ok(m) => m,
        Err(e) => return fail(StatusCode::BAD_REQUEST, "bad_request", e),
    };
    if body.get("dryRun").and_then(Value::as_bool) == Some(true) {
        let _one = n.guard.block_lock.lock().await;
        return match lockdown::plan(&n, minutes, chrono::Utc::now().timestamp()).await {
            Ok(p) => Json(json!({"ok": true, "minutes": p.plan.secs / 60, "timeout": p.plan.timeout, "until": chrono::Utc::now().timestamp() + p.plan.secs as i64, "ipv6": p.v6})).into_response(),
            Err(why) => refused(&why),
        };
    }
    match lockdown::start(&n, minutes, &Who::owner()).await {
        Ok(d) if d.ok => Json(json!({"ok": true, "blockId": d.block_id, "until": d.until, "ipv6": d.v6, "text": d.text})).into_response(),
        Ok(d) => fail(StatusCode::BAD_GATEWAY, "router", &d.text),
        Err(why) => refused(&why),
    }
}

async fn lockdown_end(State(n): State<Arc<Net>>) -> Response {
    match lockdown::end(&n, &Who::owner()).await {
        Ok(d) if d.ok => Json(json!({"ok": true, "removed": d.removed, "text": d.text})).into_response(),
        Ok(d) => fail(StatusCode::BAD_GATEWAY, "router", &d.text),
        Err(why) => refused(&why),
    }
}

/// The owner's DNS card (section 23.5): the only way to start a session of the router's sniffer.
async fn dns_start(State(n): State<Arc<Net>>, Json(body): Json<Value>) -> Response {
    let minutes = match whole_minutes(&body) {
        Ok(m) => m,
        Err(e) => return fail(StatusCode::BAD_REQUEST, "bad_request", e),
    };
    let device = body.get("device").and_then(Value::as_str).unwrap_or("");
    let dry = body.get("dryRun").and_then(Value::as_bool) == Some(true);
    match n.dns_start(device, minutes, &Who::owner(), dry).await {
        Ok(v) => Json(v).into_response(),
        Err(why) => refused(&why),
    }
}

async fn dns_session(State(n): State<Arc<Net>>) -> Response {
    Json(n.guard.sniff.status(&n.guard.detect().dns)).into_response()
}

async fn dns_stop(State(n): State<Arc<Net>>) -> Response {
    match n.dns_stop("stop").await {
        Ok(true) => Json(json!({"ok": true, "text": "the router's sniffer is stopped"})).into_response(),
        Ok(false) => fail(StatusCode::BAD_GATEWAY, "router", "the stop did not reach the router; KAgent tries again at each poll, and an alert says so"),
        Err(why) => fail(StatusCode::BAD_REQUEST, "refused", &why),
    }
}

/// The lines the owner pastes on the router, with this PC's address in them: what `kagentd mikrotik-setup` prints (section 21.7).
async fn setup(State(n): State<Arc<Net>>) -> Response {
    let pc = n.guard.local().ok().and_then(|(addrs, _)| addrs.into_iter().find(|a| a.is_ipv4() && crate::net::flows::is_lan(a))).map(|a| a.to_string()).unwrap_or_else(|| "<this-PC-IP>".into());
    Json(json!({"pc": pc, "lines": crate::net::setup_lines(&pc)})).into_response()
}

/// The owner's routes, relative to `/api`.
pub fn routes<S: Clone + Send + Sync + 'static>(net: Arc<Net>) -> Router<S> {
    Router::new()
        .route("/netguard/blocks", post(block))
        .route("/netguard/blocks/{id}", delete(undo))
        .route("/netguard/quarantine", post(quarantine_route))
        .route("/netguard/lists/{kind}", post(list_add).delete(list_remove).put(list_replace))
        .route("/netguard/devices/{mac}/name", put(name))
        .route("/netguard/pause", post(pause).delete(unpause))
        .route("/netguard/alerts/{id}/targets", get(targets))
        .route("/netguard/setup", get(setup))
        .route("/netguard/lockdown", get(lockdown_status).post(lockdown_start).delete(lockdown_end))
        .route("/netguard/dns/session", get(dns_session).post(dns_start).delete(dns_stop))
        .with_state(net)
}
