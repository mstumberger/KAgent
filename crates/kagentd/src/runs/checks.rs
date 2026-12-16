//! The owner's routes of the check commands (workflows.md sections 16.7 and 23.8): approve the commands a waiting run showed, list the
//! approvals, revoke one, the sandbox's state and each project's policy. Owner routes only: no `/api/agent/*` route, no tool, nothing
//! in MCP, no setting reaches them.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::workflow::checks::{ApprovalStore, SandboxMode};
use kagent_core::workflow::{Engine, Run};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApproveBody {
    hashes: Vec<String>,
}

/// `POST /api/runs/:id/checks/approve {hashes}`: exactly the set the card showed.
pub fn approve_run(engine: &Arc<Engine>, id: &str, body: &Value) -> Result<Run, HttpError> {
    let b: ApproveBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{hashes: [the hashes of the card]}}: {e}")))?;
    Ok(engine.approve_checks(id, &b.hashes)?)
}

fn store(engine: &Arc<Engine>) -> Result<Arc<ApprovalStore>, HttpError> {
    engine.approvals().ok_or_else(|| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", "check approvals are not available".into()))
}

/// Every approval, newest first.
pub fn list_json(engine: &Arc<Engine>) -> Result<Value, HttpError> {
    let mut all = store(engine)?.list();
    all.sort_by(|a, b| b.approved_at.cmp(&a.approved_at).then(a.id.cmp(&b.id)));
    let rows: Vec<Value> = all.iter().map(|a| json!({"id": a.id, "project": a.project, "hash": a.hash, "name": a.name, "argv": a.argv, "cwd": a.cwd, "timeout": a.timeout, "env": a.env, "files": a.files, "approvedAt": a.approved_at, "terms": kagent_core::workflow::checks::policy::approved_terms(a), "legacy": a.sandbox.is_none()})).collect();
    Ok(json!({"approvals": rows}))
}

/// What the sandbox protects and what it does not, in the page's words (section 23.9).
pub const PROTECTS: &str = "A sandboxed check cannot read your home folder (only the folders you grant, read-only), KAgent's config and token, your keys, browser profiles or session sockets; cannot write outside the task's worktree and its own temporary folder; cannot reach the network unless you tick it for that command; cannot see or signal your processes, and nothing it starts outlives it. The same holds for a workflow worker's shell commands in a sandboxed project, and a worker's file tools write only in its worktree and never read the deny list.";
pub const NOT_PROTECTED: &str = "It does not protect against a kernel or bubblewrap bug; it can change anything in the task's worktree, including build outputs you may run later; it can read the repository's history (read-only); granted folders are readable; with the network ticked it reaches the internet and services on this machine. A worker's other tools (systemd, packages, the desktop, MCP servers) run outside the sandbox under your approvals; a worker can read what the deny list does not name; a coding agent is sandboxed only when you switch on its files-only box, and then it still has the network and reads the whole system but the deny list.";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PolicyBody {
    project: String,
    mode: SandboxMode,
    #[serde(default)]
    grants: Vec<String>,
    #[serde(default)]
    network: Vec<String>,
    /// The workers' commands may reach the network (workflows.md section 29.3); absent: as it was.
    #[serde(default)]
    worker_network: Option<bool>,
    /// The coders run in the files-only box (section 29.7); absent: as it was.
    #[serde(default)]
    coder_sandbox: Option<bool>,
}

/// `GET /api/checks/sandbox`: the state on this machine, each project's policy, the deny list and the limits.
pub async fn sandbox_json(engine: &Arc<Engine>) -> Result<Value, HttpError> {
    let st = store(engine)?;
    let state = match engine.sandbox_state().await {
        Some(s) => json!({"available": s.available, "tool": s.tool, "version": s.version, "scope": s.scope, "reason": s.reason}),
        None => json!({"available": false, "tool": "", "version": "", "scope": false, "reason": "the engine's check runner has no sandbox"}),
    };
    let deny: Vec<String> = st.forbidden().deny().iter().map(|p| p.display().to_string()).collect();
    Ok(json!({
        "state": state,
        "projects": st.projects(),
        "deny": deny,
        "home": st.forbidden().home(),
        "limits": {"memoryMb": kagent_core::sandbox::checks::MEMORY_MB, "tasksMax": kagent_core::sandbox::checks::TASKS_MAX, "tmpMb": kagent_core::sandbox::checks::TMP_MB},
        "protects": PROTECTS,
        "notProtected": NOT_PROTECTED,
    }))
}

/// `PUT /api/checks/sandbox {project, mode, grants, network}`: the owner sets a project's policy; 400 names the grant and the rule.
pub fn set_policy(engine: &Arc<Engine>, body: &Value) -> Result<Value, HttpError> {
    let b: PolicyBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{project, mode: sandboxed | unsandboxed, grants: [folders], network: [command hashes], workerNetwork?, coderSandbox?}}: {e}")))?;
    let project = std::fs::canonicalize(b.project.trim()).map_err(|_| bad_request(format!("project: '{}' is not a folder on this machine", b.project)))?.to_string_lossy().to_string();
    let st = store(engine)?;
    let now = chrono::Utc::now();
    let policy = st.set_policy(&project, b.mode, &b.grants, &b.network, now).map_err(bad_request)?;
    if b.worker_network.is_some() || b.coder_sandbox.is_some() {
        st.set_workers(&project, b.worker_network.unwrap_or(policy.worker_network), b.coder_sandbox.unwrap_or(policy.coder_sandbox), now).map_err(bad_request)?;
    }
    Ok(serde_json::to_value(st.effective(&project)).unwrap_or(Value::Null))
}

pub async fn get_sandbox(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(sandbox_json(&st.runs.engine).await?).into_response())
}

pub async fn put_sandbox(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(set_policy(&st.runs.engine, &body)?).into_response())
}

pub fn revoke_one(engine: &Arc<Engine>, id: &str) -> Result<(), HttpError> {
    match store(engine)?.revoke(id) {
        Ok(true) => Ok(()),
        Ok(false) => Err(HttpError(StatusCode::NOT_FOUND, "not_found", format!("no approval '{id}'"))),
        Err(e) => Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the approvals could not be saved: {e}"))),
    }
}

pub async fn approve(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let run = approve_run(&st.runs.engine, &id, &body)?;
    let value = super::http::run_json(&run);
    let text = super::http::redact_text(st.services.redact.read().unwrap().as_ref(), &value);
    Ok((StatusCode::OK, [(axum::http::header::CONTENT_TYPE, "application/json")], text).into_response())
}

pub async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(list_json(&st.runs.engine)?).into_response())
}

pub async fn revoke(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    revoke_one(&st.runs.engine, &id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
