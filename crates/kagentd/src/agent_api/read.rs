//! The read side of `/api/agent/*` (agent-integration.md section 3): status, diagnostics, the tools, a read-only call, the changes.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::Response;
use axum::Extension;
use kagent_core::agent::outside::AgentCaller;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::ToolCall;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::allow::{self, Policy};
use super::door::Caller;
use super::limits::ANSWER_BYTES;
use super::wrap::{self, AgentError, AgentResult};
use super::AgentApi;

/// The session id of the calls of one token: never a value of a request.
pub fn session_of(token_id: &str) -> String {
    format!("agent:{token_id}")
}

pub(super) fn policy(api: &AgentApi, caller: &Caller) -> Policy {
    Policy::of(&api.settings.read().unwrap(), &caller.0)
}

pub(super) fn parse<T: for<'de> Deserialize<'de>>(body: &Bytes, shape: &str) -> AgentResult<T> {
    serde_json::from_slice(body).map_err(|e| AgentError::invalid(format!("{shape}: {e}")))
}

/// The permission mode in words an agent can pass on to its user.
fn mode_words(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "read-only: KAgent refuses every change, so a proposal is refused too",
        PermissionMode::Ask => "ask: KAgent asks the owner before every change",
        PermissionMode::Trusted => "trusted: the owner's own chat runs ordinary changes without asking; whatever an outside agent proposes still asks him",
        PermissionMode::Full => "full control: the owner's own chat runs most changes without asking; whatever an outside agent proposes still asks him",
    }
}

/// Whether a tool is on offer to the token at all: its group is listed (to read or to propose), it is not a never-tool, and it is on.
fn offered(api: &AgentApi, p: &Policy, name: &str) -> bool {
    (p.may_read(name) || p.may_propose(name)) && api.agent.tool_enabled(name)
}

/// `GET /api/agent/status`.
pub async fn status(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>) -> Response {
    let p = policy(&api, &caller);
    let contracts = api.agent.tools().contracts();
    let readable = contracts.iter().filter(|c| c.read_only && p.may_read(&c.name) && api.agent.tool_enabled(&c.name)).count();
    let offered_n = contracts.iter().filter(|c| offered(&api, &p, &c.name)).count();
    let mode = api.agent.permissions().mode();
    let can_do: Vec<&str> = if p.is_research() {
        vec!["diagnose this machine (read-only)", "call the read-only tools of the research list; nothing can be proposed or changed by this token"]
    } else {
        vec!["diagnose this machine (read-only)", "call read-only tools of the groups the owner allowed", "propose a change: only the owner approves it, in KAgent", "undo a change this token made, by a proposal"]
    };
    wrap::ok(json!({
        "version": api.version,
        "token": {"id": caller.0.id, "name": caller.0.name, "expiresAt": caller.0.expires_at},
        "permissionMode": {"mode": mode, "words": mode_words(mode)},
        "canDo": can_do,
        "allow": {"read": p.read, "propose": p.propose},
        "tools": {"readable": readable, "offered": offered_n},
        "limits": {"requestsPerMinute": api.limits.per_minute, "concurrentCalls": api.limits.concurrent, "answerBytes": ANSWER_BYTES, "bytesPerMinute": api.limits.bytes_per_minute},
        "rule": "You can ask. The owner approves in KAgent. Never try to approve yourself or to reach the daemon another way.",
    }))
}

/// The checks of the checkup that belong to an area.
fn in_area(area: &str, name: &str) -> bool {
    match area {
        "all" => true,
        "cpu" => name.contains("CPU") || name == "hottest sensor",
        "memory" => name.contains("memory") || name.starts_with("swap"),
        "disk" => name.starts_with("disk"),
        "services" => name.contains("services") || name.contains("errors logged"),
        "network" => false,
        _ => false,
    }
}

/// `GET /api/agent/diagnose?area=cpu|memory|disk|services|network|all`: the owner's own diagnostics, bounded to 60 checks.
pub async fn diagnose(Extension(api): Extension<Arc<AgentApi>>, Query(q): Query<HashMap<String, String>>) -> AgentResult<Response> {
    let area = q.get("area").map(String::as_str).unwrap_or("all");
    if !["all", "cpu", "memory", "disk", "services", "network"].contains(&area) {
        return Err(AgentError::invalid("area is cpu, memory, disk, services, network or all"));
    }
    let ctx = kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    let (check, snapshot) = tokio::join!(kagent_core::tools::timeline::checkup(&ctx), kagent_core::tools::sys::system_snapshot());
    let w = api.wrap();
    let checks: Vec<Value> = check["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| in_area(area, c["name"].as_str().unwrap_or("")))
        .take(60)
        .map(|c| json!({"name": c["name"], "status": c["status"], "detail": w.text(c["detail"].as_str().unwrap_or("")), "penalty": c["penalty"]}))
        .collect();
    let system = match area {
        "cpu" => json!({"cpu": snapshot["cpu"], "loadAvg": snapshot["loadAvg"], "temperatures": snapshot["temperatures"]}),
        "memory" => json!({"memoryMiB": snapshot["memoryMiB"]}),
        "disk" | "services" | "network" => json!({}),
        _ => json!({"hostname": snapshot["hostname"], "distro": snapshot["distro"], "kernel": snapshot["kernel"], "arch": snapshot["arch"], "uptimeHours": snapshot["uptimeHours"], "loadAvg": snapshot["loadAvg"], "cpu": snapshot["cpu"], "memoryMiB": snapshot["memoryMiB"], "temperatures": snapshot["temperatures"], "battery": snapshot["battery"]}),
    };
    let note = if area == "network" { "this version has no network checks: call a tool of the network group" } else { "" };
    Ok(w.ok(json!({"area": area, "score": check["score"], "checks": checks, "system": system, "note": note})))
}

/// `GET /api/agent/tools`: what this token may use, with the assessment and the schema.
pub async fn tools(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>) -> Response {
    let p = policy(&api, &caller);
    let list: Vec<Value> = api
        .agent
        .tools()
        .contracts()
        .into_iter()
        .filter(|c| offered(&api, &p, &c.name) && if c.read_only { p.may_read(&c.name) } else { p.may_propose(&c.name) })
        .map(|c| {
            let callable = c.read_only && p.may_read(&c.name);
            let proposable = p.may_propose(&c.name) && !c.read_only;
            // A tool that changes things can still be read-only for some input (`systemd` status): such a call is callable.
            let mixed = !c.read_only && p.may_read(&c.name);
            json!({
                "name": c.name,
                "group": kagent_core::tools::group_of(&c.name),
                "description": c.description,
                "inputSchema": c.input_schema,
                "readOnly": c.read_only,
                "destructive": c.destructive,
                "privileged": c.privileged,
                "risk": c.risk,
                "access": if callable { "call" } else { "proposal" },
                "callable": callable,
                "proposable": proposable,
                "readOnlyInputsCallable": mixed,
            })
        })
        .collect();
    wrap::ok(json!({"tools": list, "note": "access `call`: a read-only tool, run it with `call`. access `proposal`: it changes something; `propose` it and the owner decides."}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallIn {
    tool: String,
    #[serde(default)]
    input: Option<Value>,
}

/// `POST /api/agent/call {tool, input}`: a READ-ONLY tool; anything else is refused and nothing runs.
pub async fn call(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>, body: Bytes) -> AgentResult<Response> {
    let input: CallIn = parse(&body, "a call is {tool, input?}")?;
    let p = policy(&api, &caller);
    let tool_call = ToolCall { id: format!("agent_{}", uuid::Uuid::new_v4().simple()), name: input.tool.clone(), input: input.input.unwrap_or(json!({})) };
    let Some(a) = api.agent.assess_for_agent(&tool_call) else {
        return Err(AgentError::not_found(format!("no tool named '{}'", input.tool)));
    };
    if !offered(&api, &p, &input.tool) {
        return Err(AgentError::refused(format!("this token may not use the tool '{}'", input.tool)));
    }
    if allow::touches(&a.input, &allow::kagent_folders()) {
        return Err(AgentError::refused("a path inside KAgent's own folders is never available to an outside agent"));
    }
    if !a.issues.is_empty() {
        return Err(AgentError::invalid(format!("invalid input for {}: {}", input.tool, a.issues.join("; "))));
    }
    let x = &a.assessment;
    if !(x.read_only && !x.privileged && !x.destructive && !x.remote_asks) {
        return Err(if p.may_propose(&input.tool) {
            AgentError(StatusCode::FORBIDDEN, "needs_proposal", format!("'{}' with this input changes something or is not a plain read: propose it with `propose`, the owner decides", input.tool))
        } else {
            AgentError::refused(format!("'{}' with this input is not a read-only call, and this token may not propose it", input.tool))
        });
    }
    if !p.may_read(&input.tool) {
        return Err(AgentError::refused(format!("this token may not read with '{}'", input.tool)));
    }
    // A research run's token (coders.md section 14.4): the project rule, and no call that would raise a card.
    if p.is_research() {
        super::research::check_call(&api, &session_of(&caller.0.id), &tool_call, &a.input, x)?;
    }
    if let Err(secs) = api.limits.output_room(&caller.0.id, Instant::now()) {
        return Ok(AgentError::rate_limited(secs, &format!("{} bytes of output a minute", api.limits.bytes_per_minute)));
    }
    let Some(_place) = api.limits.start_call(&caller.0.id) else {
        return Ok(AgentError::rate_limited(2, &format!("{} calls at once", api.limits.concurrent)));
    };
    let privilege = api.settings.read().unwrap().privilege_method();
    let started = Instant::now();
    let who = AgentCaller { name: caller.0.name.clone(), no_card: p.is_research(), ..Default::default() };
    let (msg, status) = api.agent.execute_agent_call_as(&session_of(&caller.0.id), &tool_call, &CancellationToken::new(), privilege, who).await;
    let (text, cut) = wrap::cut(&msg.content, ANSWER_BYTES);
    api.limits.charge(&caller.0.id, text.len(), Instant::now());
    let w = api.wrap();
    Ok(w.ok(json!({
        "tool": input.tool,
        "status": format!("{status:?}").to_lowercase(),
        "output": w.text(text),
        "outputCut": cut,
        "durationMs": started.elapsed().as_millis() as u64,
    })))
}

/// `GET /api/agent/changes?limit=`: the journal entries made through this token, newest first. Another token's are not shown.
pub async fn changes(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>, Query(q): Query<HashMap<String, String>>) -> AgentResult<Response> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(20).clamp(1, 100);
    let Some(services) = api.agent.services() else {
        return Err(AgentError(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "the change journal is not available".into()));
    };
    let mine = session_of(&caller.0.id);
    let w = api.wrap();
    let list: Vec<Value> = services
        .journal
        .list(1000)
        .into_iter()
        .filter(|c| c.session_id == mine)
        .take(limit)
        .map(|c| json!({"id": c.id, "ts": c.ts, "tool": c.tool, "summary": w.text(&c.summary), "status": c.status, "undoable": c.undo.is_some() && c.status == kagent_core::journal::ChangeStatus::Applied, "privileged": c.privileged}))
        .collect();
    Ok(w.ok(json!({"changes": list})))
}
