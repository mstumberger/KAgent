//! HTTP API handlers (docs/specs/api.md section 3, phase-1 subset).

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::SendOutcome;
use kagent_core::permission::{ApprovalDecision, PermissionBroker};
use kagent_core::protocol::Via;
use kagent_core::remote::step_up::StepUpProof;
use kagent_core::tools;

use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

pub(crate) mod artifacts;
pub(crate) mod images;
pub(crate) mod providers;
pub use images::{get_image, post_image, UPLOAD_BODY_BYTES};
pub use artifacts::{get_artifact, get_artifact_meta, post_artifact, post_artifact_telegram, UPLOAD_BODY_BYTES as ARTIFACT_BODY_BYTES};
pub use providers::{
    add_provider, delete_provider, fetch_models, list_models, list_providers, provider_order, provider_templates, test_provider, update_provider,
};
pub(crate) use providers::{check_model_roles, embedding_models, named_models, refresh_unlisted};
#[cfg(test)]
pub(crate) use providers::add as add_provider_to_store;

fn ok_json(v: Value) -> Response {
    (StatusCode::OK, Json(v)).into_response()
}

// ------------------------------------------------------------------ state / settings

pub async fn get_state(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let sessions = st.agent.store().list().await.map_err(internal)?;
    let mut running = Vec::new();
    for s in &sessions {
        if st.agent.is_running(&s.id).await {
            running.push(s.id.clone());
        }
    }
    let chat_valid = providers::chat_model_valid(&st.providers, &st.settings.read().unwrap().chat_model);
    Ok(ok_json(json!({
        "version": st.version,
        "buildCommit": crate::build_info::COMMIT,
        "buildTree": crate::build_info::TREE,
        "settings": crate::seccheck::settings::answer(serde_json::to_value(&*st.settings.read().unwrap()).unwrap_or_default()),
        "pendingApprovals": st.agent.broker().pending(),
        "running": running,
        "chatModelValid": chat_valid,
        "privHelper": st.services.priv_client.status(),
        "daemonPath": kagent_core::tools::privop::kagentd_path(),
        "platform": {"desktop": kagent_core::platform::desktop().name(), "wayland": kagent_core::platform::wayland(), "packages": kagent_core::platform::package_manager().name()},
        "alertsOpen": st.alerts.open_count(),
        // The installed version of the list of what is new (whats-new.md section 7.4): the page tells a new version from a seen one.
        "whatsNew": crate::whats_new::installed(),
        // The median of the last 5 brain turns of a voice session, in ms (null: none yet).
        "voice": {"thinkMedianMs": crate::live::think_median_ms()},
    })))
}

pub async fn put_settings(State(st): State<Arc<AppState>>, Json(patch): Json<Value>) -> ApiResult<Response> {
    // security-checks.md section 4: the owner's change of the section is sealed, unless it had been changed outside before.
    let seals = patch.get(crate::seccheck::settings::KEY).is_some() && !st.seccheck.changed_outside();
    // Section 22.3 P5: which switches change is on the disk before they do.
    let record = st.seccheck.switches_record(&patch);
    if let Some(record) = &record {
        st.seccheck.record_change(record.clone()).map_err(|r| HttpError(r.status(), r.code, r.message))?;
    }
    let after = match crate::settings_apply::apply(&st, patch).await {
        Ok(after) => after,
        Err(e) => {
            record.into_iter().for_each(|r| st.seccheck.record_refused(r, "refused"));
            return Err(e);
        }
    };
    if seals {
        st.seccheck.seal_current();
    }
    // A server that was switched off loses where its logs were read up to, at once.
    st.seccheck.signs_prune();
    Ok(ok_json(crate::seccheck::settings::answer(after)))
}

pub(crate) fn internal(e: anyhow::Error) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}"))
}

// ------------------------------------------------------------------ tools / sessions

/// Groups exposed over MCP (config.md: mcpToolGroups; empty = this default).
pub fn mcp_groups(st: &AppState) -> Vec<String> {
    let g = st.settings.read().unwrap().mcp_tool_groups.clone();
    if g.is_empty() {
        ["system", "kernel", "services", "files", "hardware"].iter().map(|s| s.to_string()).collect()
    } else {
        g
    }
}

pub async fn list_tools(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let groups = st.settings.read().unwrap().tool_groups.clone();
    let mcp = mcp_groups(&st);
    let tools: Vec<Value> = st
        .agent
        .tools()
        .contracts()
        .iter()
            .map(|c| {
                let group = tools::group_of(&c.name);
                json!({
                    "contract": c,
                    "group": group,
                    // An empty toolGroups means every group.
                    "enabled": if tools::is_mcp(&c.name) { st.agent.tool_enabled(&c.name) } else { groups.is_empty() || groups.iter().any(|g| g == group) },
                    "mcp": mcp.iter().any(|g| g == group),
                })
            })
            .collect();
    Ok(ok_json(json!({"tools": tools})))
}

/// `GET /api/sessions?parent=<id>` lists a session's children; without `parent`,
/// subagent sessions are not listed.
pub async fn list_sessions(
    State(st): State<Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let parent = q.get("parent").map(String::as_str).filter(|p| !p.is_empty());
    let project = q.get("project").map(String::as_str).filter(|p| !p.is_empty());
    crate::project_api::list_filters(parent, project)?;
    let mut listed = crate::subagents::listed(st.agent.store().list().await.map_err(internal)?, parent, project);
    for m in &mut listed {
        m.message_count = st.agent.store().load_messages(&m.id).await.map(|v| v.len()).unwrap_or(0);
    }
    // Each with `agents`, how many of its subagents run or wait for a slot (api.md section 6):
    // the finished ones live in the cards of the transcript, not in the count.
    let sessions: Vec<Value> = listed
        .iter()
        .map(|m| {
            let live = st
                .agent
                .children_of(&m.id)
                .into_iter()
                .filter(|c| matches!(c.status, kagent_core::agent::children::ChildStatus::Queued | kagent_core::agent::children::ChildStatus::Running))
                .count();
            crate::subagents::with_agents(m, live)
        })
        .collect();
    Ok(ok_json(json!({"sessions": sessions})))
}

pub async fn create_session(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let default_model = st.settings.read().unwrap().chat_model.clone();
    // The folder is checked first: a refused create makes no session.
    let (body, folder) = crate::project_api::split_create(&body).await?;
    crate::project_api::phone::may_go(crate::project_api::phone::Folders::of(&st).await.as_ref(), folder.as_deref(), None)?;
    let mut meta = crate::model_api::create(st.agent.store(), &st.providers, &default_model, &body).await?;
    if let Some(folder) = folder {
        meta = crate::project_api::create_in(st.agent.store(), meta, folder).await?;
    }
    Ok((StatusCode::CREATED, Json(meta)).into_response())
}

pub async fn get_session(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let meta = st.agent.store().meta(&id).await.map_err(|e| not_found(format!("{e:#}")))?;
    let messages = st.agent.messages(&id).await.map_err(internal)?;
    Ok(ok_json(json!({"meta": meta, "messages": messages})))
}

pub async fn delete_session(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    // An unknown session is a 404, and a running one (or one with a running subagent) a 409: stop it first (shell.md section 5).
    st.agent.store().meta(&id).await.map_err(|_| not_found(format!("session {id} not found")))?;
    crate::project_api::refuse_running(&st.agent, &id).await?;
    // Cancels and deletes the subagents of the session too (agents.md section 2).
    let gone = st.widgets.family(st.agent.store(), &id).await;
    // Its open media jobs are cancelled and their rows go (media.md section 9.2).
    for one in &gone {
        st.research.forget(one);
        st.media.forget_session_jobs(one).await;
    }
    st.agent.delete_session(&id).await.map_err(internal)?;
    // Their inline widgets and diagrams go with them (widgets.md section 5, diagrams.md section 4).
    st.widgets.remove_all(&gone).await;
    st.diagrams.remove_all(&gone).await;
    // The other windows read their list again: one that had this conversation open leaves it.
    let _ = st.events.send(kagent_core::protocol::AgentEvent::SessionUpdated { session_id: id, title: String::new() });
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn post_message(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    // Text, images or both (vision.md section 1): images alone are a message.
    let image_ids = images::image_ids(&body)?;
    let text = body.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let document_ids = images::document_ids(&body)?;
    if text.trim().is_empty() && image_ids.is_empty() && document_ids.is_empty() {
        return Err(bad_request("text required (or images: [id], documents: [id])"));
    }
    let via = match body.get("via").and_then(Value::as_str) {
        Some("voice") => Via::Voice,
        _ => Via::Text,
    };
    // `/plan <request>` starts the turn in plan mode and loses the prefix (plan-todo.md section 2).
    let (text, plan) = crate::plan_api::split_plan(text, body.get("plan").and_then(Value::as_bool));
    if text.trim().is_empty() && image_ids.is_empty() && document_ids.is_empty() {
        return Err(bad_request("text required"));
    }
    st.calendar.hear(&text);
    let meta = st.agent.store().meta(&id).await.map_err(|e| not_found(format!("{e:#}")))?;
    if meta.origin == kagent_core::session::SessionOrigin::Subagent {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", "the session of a subagent is read-only: talk to the session that started it".into()));
    }
    // A message that starts with `/<skill>` gives its turn that skill's body (skills.md section 6).
    // Only a skill the project rules let into this conversation's turn (skills.md section 13): the scope its turn will have.
    let scope = {
        let s = st.settings.read().unwrap();
        let turn = kagent_core::agent::TurnContext { session_id: id.clone(), user_text: String::new(), project: meta.project.clone(), model_ref: meta.model.clone().unwrap_or_default(), ..Default::default() };
        crate::turn_config::recall_scope(&turn, &s)
    };
    let mut opts = st.skills.turn_opts_in(&text, Some(&scope));
    opts.plan = plan;
    opts.by_owner = true;
    opts.images = images::message_images(st.agent.store(), &id, &image_ids).await?;
    // A PDF on the message (ocr.md section 12.8): its first pages, as fenced text, after what the owner typed.
    let text = images::with_documents(&st.ocr, st.agent.store(), &id, text, &document_ids).await?;
    let outcome = match st.agent.send_with(&id, text, via, opts).await {
        Ok(outcome) => outcome,
        // The notice has been sent; the answer says the same (vision.md section 2).
        Err(e) => match e.downcast_ref::<kagent_core::agent::vision::Refused>() {
            Some(refused) => return Err(HttpError(StatusCode::CONFLICT, "refused", refused.0.clone())),
            None => return Err(internal(e)),
        },
    };
    let body = match outcome {
        SendOutcome::Started { turn_id, .. } => json!({"status": "started", "turnId": turn_id}),
        SendOutcome::Queued => json!({"status": "queued"}),
    };
    Ok(ok_json(body))
}

/// `POST /api/sessions/:id/retry`: a turn on the stored history, without a new message (api.md section 21).
pub async fn retry_session(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    use kagent_core::agent::last_turn::RetryRefused;
    let meta = st.agent.store().meta(&id).await.map_err(|e| not_found(format!("{e:#}")))?;
    if meta.origin == kagent_core::session::SessionOrigin::Subagent {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", "the session of a subagent is read-only: talk to the session that started it".into()));
    }
    match st.agent.retry(&id).await {
        Ok(SendOutcome::Started { turn_id, .. }) => Ok(ok_json(json!({"status": "started", "turnId": turn_id}))),
        Ok(SendOutcome::Queued) => Err(HttpError(StatusCode::CONFLICT, "conflict", RetryRefused::Running.to_string())),
        Err(RetryRefused::Running) => Err(HttpError(StatusCode::CONFLICT, "conflict", RetryRefused::Running.to_string())),
        Err(RetryRefused::Nothing(why)) => Err(bad_request(why)),
        Err(RetryRefused::Other(e)) => Err(internal(e)),
    }
}

pub async fn cancel_session(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let cancelled = st.agent.stop_by_owner(&id).await;
    Ok(ok_json(json!({"cancelled": cancelled})))
}

pub async fn resolve_approval(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    // Only the door of a Paired device puts one there, after its check (remote.md section 9.4).
    proof: Option<axum::Extension<StepUpProof>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    answer_card(st.agent.broker(), &id, &body, proof.as_ref().map(|p| &p.0))
}

/// The answer to a card, from the window or from a phone; `proof`: the Step-up it came with.
pub fn answer_card(broker: &PermissionBroker, id: &str, body: &Value, proof: Option<&StepUpProof>) -> ApiResult<Response> {
    let decision = body.get("decision").and_then(Value::as_str).ok_or_else(|| bad_request("decision required"))?;
    let d = match decision {
        "allowOnce" => ApprovalDecision::AllowOnce,
        "allowSession" => ApprovalDecision::AllowSession,
        "allowAlways" => ApprovalDecision::AllowAlways,
        "deny" => ApprovalDecision::Deny { reason: body.get("reason").and_then(Value::as_str).map(str::to_string) },
        // A question card (tools.md section 19b): `answer` is `{"<question>": "<label>" | [<labels>]}`.
        "answer" => ApprovalDecision::Answer { answer: body.get("answer").cloned().ok_or_else(|| bad_request("answer required"))? },
        other => return Err(bad_request(format!("unknown decision '{other}'"))),
    };
    // Some cards are the machine's alone (security-checks.md section 10). The broker refuses them too; this says why.
    if kagent_core::audit::remote::current().is_some() && !matches!(d, ApprovalDecision::Deny { .. }) && broker.at_the_machine_only(id) {
        return Err(HttpError(StatusCode::FORBIDDEN, "machine_only", "this card is answered at the machine only".into()));
    }
    // From a phone a dangerous card needs a Step-up (remote.md section 9.2 A). The broker refuses it too; this says why.
    if kagent_core::audit::remote::current().is_some() && proof.is_none() && broker.step_up_needed(id, &d) {
        return Err(crate::remote::door::step_up_required());
    }
    if broker.resolve_proven(id, d, proof) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(not_found("approval already resolved or expired"))
    }
}

pub async fn stop_all(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    // Count tool process groups alive now; cancellation kills each group.
    let processes = kagent_core::tools::exec::running_process_groups();
    let cancelled = st.agent.stop_all().await;
    // The screen watch is a running activity too (screen-watch.md section 4).
    st.screen_watch.stop();
    // The daemon's own microphone closes too (voice-audio.md section 4).
    st.voice_audio.stop();
    // A weekly health check that is running ends too (health.md section 9.3), and the self queue's run (factory.md section 10.1).
    st.tasks.stop_kind(crate::tasks::store::KIND_HEALTH);
    st.tasks.stop_kind(crate::tasks::store::KIND_SELF);
    Ok(ok_json(json!({"cancelledTurns": cancelled, "killedProcesses": processes, "queue": st.desk.pause_unsaved()})))
}

/// GET /api/doctor: model-free health check (System view, plasmoid).
pub async fn get_doctor() -> ApiResult<Response> {
    let ctx = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    Ok(ok_json(kagent_core::tools::timeline::checkup(&ctx).await))
}

pub async fn get_system() -> ApiResult<Response> {
    let snapshot = kagent_core::tools::sys::system_snapshot().await;
    Ok(ok_json(snapshot))
}

// ------------------------------------------------------------------ audit (S6)

pub async fn get_audit(State(st): State<Arc<AppState>>, axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let path = crate::paths::Paths::resolve().data.join("audit.jsonl");
    let limit = params.get("limit").and_then(|l| l.parse::<usize>().ok()).unwrap_or(100).min(1000);
    let raw = std::fs::read_to_string(&path).unwrap_or_default();
    let records: Vec<Value> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take(limit)
        .collect();
    let _ = st;
    Ok(ok_json(json!({"records": records})))
}

pub async fn verify_audit() -> ApiResult<Response> {
    let path = crate::paths::Paths::resolve().data.join("audit.jsonl");
    match kagent_core::audit::verify(&path) {
        Ok(count) => Ok(ok_json(json!({"ok": true, "count": count}))),
        Err((line, reason)) => Ok(ok_json(json!({"ok": false, "brokenAt": line, "reason": reason}))),
    }
}

// ---------------------------------------------------------------- changes (S8)

pub async fn list_changes(
    State(st): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let limit = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50usize).min(500);
    Ok(ok_json(serde_json::to_value(st.services.journal.list(limit)).unwrap_or(Value::Null)))
}

/// Undo goes through the normal tool path (approval, audit, events) as `undo_change`.
pub async fn undo_change(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.services.journal.get(&id).map_err(|_| not_found(format!("no change {id}")))?;
    let call = kagent_core::protocol::ToolCall {
        id: format!("ui_{}", uuid::Uuid::new_v4().simple()),
        name: "undo_change".into(),
        input: json!({"change_id": id}),
    };
    let privilege = st.settings.read().unwrap().privilege_method();
    let cancel = tokio_util::sync::CancellationToken::new();
    let (msg, status) = st.agent.execute_call("ui", "ui", &call, &cancel, privilege).await;
    let change = st.services.journal.get(&id).map_err(internal)?;
    Ok(ok_json(json!({"status": status, "output": msg.content, "change": change})))
}

// ---------------------------------------------------------------- direct tool calls of the window

/// The session of a call the owner's own window makes (`POST /api/ui/tools/:name/call`). Outside agents do not come this way: they
/// use `/api/agent/*` with an agent token (agent-integration.md), and the old MCP route is gone.
pub const UI_SESSION: &str = "ui";

/// A tool the owner's window runs itself (the Security report, "Open" of a skill's file): session `ui`, the
/// origin of the chat, no group filter.
pub async fn call_tool_ui(
    State(st): State<Arc<AppState>>,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let call = kagent_core::protocol::ToolCall {
        id: format!("{UI_SESSION}_{}", uuid::Uuid::new_v4().simple()),
        name,
        input: body.get("input").cloned().unwrap_or(json!({})),
    };
    let privilege = st.settings.read().unwrap().privilege_method();
    let started = std::time::Instant::now();
    let cancel = CancellationToken::new();
    let (msg, status) = match kagent_core::audit::remote::current() {
        None => st.agent.execute_call(UI_SESSION, UI_SESSION, &call, &cancel, privilege).await,
        // A Paired device's call: the door drops this handler when the device is out (remote.md section 10.2). The call goes on in a task of
        // its own to be cancelled then, as the Stop button does it, so a command ends with everything it started.
        by => {
            let _with_the_request = cancel.clone().drop_guard();
            let agent = st.agent.clone();
            let run = async move { agent.execute_call(UI_SESSION, UI_SESSION, &call, &cancel, privilege).await };
            tokio::spawn(kagent_core::audit::remote::scope(by, run)).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the call did not end: {e}")))?
        }
    };
    Ok(ok_json(json!({"status": status, "output": msg.content, "durationMs": started.elapsed().as_millis() as u64})))
}
