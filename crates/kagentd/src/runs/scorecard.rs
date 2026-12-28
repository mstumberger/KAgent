//! The scorecard's routes (workflows.md section 18.5): the owner reads it and the owner resets it. Owner routes only: no `/api/agent/*` route, no
//! tool that writes it, nothing in MCP (tests per surface: `agent_api/tests_scorecard.rs`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use kagent_core::workflow::scorecard::{groups, workflows, Filter, MIN_SAMPLES};
use kagent_core::workflow::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

/// `GET /api/scorecard?workflow=&days=&byClass=1&comparison=only|exclude&backtests=1`. The replays of backtests are left out unless asked for.
pub fn get(engine: &Arc<Engine>, q: &HashMap<String, String>) -> Result<Value, HttpError> {
    let days = match q.get("days").map(|d| d.trim()).filter(|d| !d.is_empty()) {
        None => None,
        Some(d) => Some(d.parse::<u32>().ok().filter(|d| (1..=3650).contains(d)).ok_or_else(|| bad_request("days: a whole number of days, 1 to 3650"))?),
    };
    let filter = Filter { workflow: q.get("workflow").map(|w| w.trim().to_string()).filter(|w| !w.is_empty()), days, by_class: matches!(q.get("byClass").map(String::as_str), Some("1" | "true")), comparison: kagent_core::workflow::scorecard::Mix::parse(q.get("comparison").map(String::as_str)), backtests: matches!(q.get("backtests").map(String::as_str), Some("1" | "true")) };
    let Some(sc) = engine.scorecard() else { return Ok(json!({"minSamples": MIN_SAMPLES, "rows": 0, "since": null, "dropped": 0, "groups": [], "workflows": []})) };
    let (mut rows, dropped) = sc.snapshot();
    // Left out of everything the page shows: the count, the date and the list of workflows too.
    rows.retain(|r| filter.backtests || !r.backtest);
    let since = rows.iter().map(|r| r.at).min();
    let g = groups(&rows, &filter, engine.now().timestamp());
    Ok(json!({"minSamples": MIN_SAMPLES, "rows": rows.len(), "since": since, "dropped": dropped, "groups": g, "workflows": workflows(&rows)}))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResetBody {
    confirm: bool,
}

/// `POST /api/scorecard/reset {confirm: true}`: every row is removed.
pub fn reset(engine: &Arc<Engine>, body: &Value) -> Result<Value, HttpError> {
    let b: ResetBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{confirm: true}}: {e}")))?;
    if !b.confirm {
        return Err(bad_request("confirm: true is needed to reset the scorecard"));
    }
    let removed = engine.scorecard().map_or(0, |s| s.reset());
    Ok(json!({"ok": true, "removed": removed}))
}

pub async fn get_route(State(st): State<Arc<AppState>>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    Ok(super::http::redacted(&st, StatusCode::OK, get(&st.runs.engine, &q)?))
}

pub async fn post_reset(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(super::http::redacted(&st, StatusCode::OK, reset(&st.runs.engine, &body)?))
}
