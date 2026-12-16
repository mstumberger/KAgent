//! The pins of a run and "re-run with the same pins" (workflows.md section 28). The run's JSON carries the pins without the recorded
//! prompts (a prompt is the owner's text: it goes to the page only when he opens it, `GET /api/runs/:id/pins`); the re-run is a route
//! of the owner, not of `/api/agent/*`, and no tool starts one.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use kagent_core::workflow::pins::short;
use kagent_core::workflow::{Engine, Run};
use serde_json::{json, Value};

use super::http::redacted;
use crate::server::{ApiResult, HttpError};
use crate::AppState;

/// The pins as the run's JSON shows them: hashes, names, models, the size of each recorded prompt; never the prompt itself.
pub fn pins_json(run: &Run) -> Value {
    let Some(pins) = &run.pins else { return Value::Null };
    let profiles: Vec<Value> = pins
        .profiles
        .iter()
        .map(|p| {
            let chars = p.subagent.as_ref().map(|s| s.prompt.chars().count());
            json!({"kind": p.kind, "name": p.name, "hash": p.hash, "short": short(&p.hash), "model": p.model, "recorded": p.withheld.is_none(), "withheld": p.withheld, "promptChars": chars})
        })
        .collect();
    json!({"version": pins.version, "engine": pins.engine, "definitionHash": pins.definition_hash, "definitionShort": short(&pins.definition_hash),
        "checksHash": pins.checks_hash, "checksShort": short(&pins.checks_hash), "checks": run.definition.checks.len(), "profiles": profiles, "models": pins.models, "rerunOf": pins.rerun_of})
}

/// What the page needs for the button: whether the run can be started again from its pins now, and if not, the first thing that is missing.
pub fn rerun_view(engine: &Engine, run: &Run) -> Value {
    if run.pins.is_none() {
        return json!({"ok": false, "pinned": false, "why": "this run was made before runs recorded their pins: it has no pins to run again"});
    }
    match engine.pins_missing(run) {
        Ok(()) => json!({"ok": true, "pinned": true}),
        Err(e) => json!({"ok": false, "pinned": true, "why": e.to_string()}),
    }
}

/// `POST /api/runs/:id/rerun`: a new run from the pins of this one. The owner's act; the new run goes through the same approvals as any.
pub async fn post_rerun(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = st.runs.engine.rerun(&id, true).await?;
    Ok(redacted(&st, StatusCode::CREATED, super::http::run_view(&st, &run)))
}

/// `GET /api/runs/:id/pins`: the recorded profiles with their prompts, for the owner who opens them.
pub async fn get_pins(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = st.runs.engine.get(&id).ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("no run '{id}'")))?;
    let pins = run.pins.as_ref().ok_or_else(|| HttpError(StatusCode::NOT_FOUND, "not_found", format!("run {id} has no recorded pins")))?;
    Ok(redacted(&st, StatusCode::OK, json!({"pins": pins, "definition": run.definition})))
}
