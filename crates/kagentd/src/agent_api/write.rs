//! `propose`, `apply` and `undo` of `/api/agent/*` (agent-integration.md section 5). A proposal is the exact calls, stored; the owner's card
//! is raised when it is made; `apply` takes only its id and runs the stored calls once he approved. Nothing here answers a card.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::Response;
use axum::Extension;
use chrono::Utc;
use kagent_core::agent::outside::AgentCaller;
use kagent_core::permission::{AgentAsk, ApprovalDecision, ApprovalKind, ApprovalRequest, ApprovalVia, Decision, Origin};
use kagent_core::protocol::ToolCall;
use kagent_core::tool::Risk;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::allow;
use super::door::Caller;
use super::limits::ANSWER_BYTES;
use super::proposals::{CallResult, PCall, Proposal, State, MAX_CALLS, MAX_OPEN, MAX_REASON};
use super::read::{parse, session_of};
use super::tokens::TokenView;
use super::wrap::{self, AgentError, AgentResult, Wrap};
use super::AgentApi;

/// How long one `apply` waits for the owner when the agent does not say.
const DEFAULT_WAIT: u64 = 25;
const MAX_WAIT: u64 = 60;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCall {
    tool: String,
    #[serde(default)]
    input: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeIn {
    reason: String,
    calls: Vec<RawCall>,
}

/// The reason, as the owner will read it: one line of text, cleaned, at most 300 characters. It stays the agent's claim.
fn reason_of(raw: &str) -> AgentResult<String> {
    let one: String = wrap::sanitize(raw).split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() {
        return Err(AgentError::invalid("a proposal needs a reason: say in a sentence why (the owner reads it, marked as yours)"));
    }
    if one.chars().count() > MAX_REASON {
        return Err(AgentError::invalid(format!("the reason is at most {MAX_REASON} characters")));
    }
    Ok(one)
}

fn risk_word(r: Risk) -> String {
    format!("{r:?}").to_lowercase()
}

/// One call of a proposal, checked and previewed: nothing runs.
async fn prepare(api: &AgentApi, token: &TokenView, raw: RawCall) -> AgentResult<PCall> {
    let p = allow::Policy::of(&api.settings.read().unwrap(), token);
    let call = ToolCall { id: format!("agent_{}", uuid::Uuid::new_v4().simple()), name: raw.tool.clone(), input: raw.input.unwrap_or(json!({})) };
    // What the card says may need a lookup (an event to move): done before the assessment, as a call of the chat does.
    api.agent.prime_call(&call).await;
    let Some(a) = api.agent.assess_for_agent(&call) else {
        return Err(AgentError::not_found(format!("no tool named '{}'", raw.tool)));
    };
    if !api.agent.tool_enabled(&raw.tool) || !p.may_propose(&raw.tool) {
        return Err(AgentError::refused(format!("this token may not propose '{}': it is not in a tool group the owner allowed it to ask for", raw.tool)));
    }
    if allow::touches(&a.input, &allow::kagent_folders()) {
        return Err(AgentError::refused("a path inside KAgent's own folders is never available to an outside agent"));
    }
    if !a.issues.is_empty() {
        return Err(AgentError::invalid(format!("invalid input for {}: {}", raw.tool, a.issues.join("; "))));
    }
    let x = &a.assessment;
    if x.read_only && !x.privileged && !x.destructive && !x.remote_asks {
        return Err(AgentError::invalid(format!("'{}' with this input is read-only: use `call`, no proposal is needed", raw.tool)));
    }
    if let Decision::Deny { reason } = api.agent.permissions().evaluate_from(&session_of(&token.id), &raw.tool, x, Origin::Agent) {
        return Err(AgentError::refused(format!("KAgent refuses this now: {reason}")));
    }
    let privilege = api.settings.read().unwrap().privilege_method();
    let preview = api.agent.preview_for_agent(&call, privilege).await;
    let asks = x.full_asks.then(|| x.ask_reason.clone()).flatten().or_else(|| x.danger.clone());
    Ok(PCall { id: call.id, tool: raw.tool, input: a.input, summary: x.summary.clone(), risk: x.risk, destructive: x.destructive, privileged: x.privileged, widens: x.signed_from_phone(), preview, asks })
}

/// What the card says about the calls: `1. tool: summary`, with their previews.
fn card_preview(calls: &[PCall]) -> Option<String> {
    let parts: Vec<String> = calls.iter().filter_map(|c| c.preview.as_ref().map(|p| format!("{}:\n{p}", c.tool))).collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// The card's reason: what of it asks every time in the chat too (an install, what it deletes), then that an outside agent asks.
fn card_reason(calls: &[PCall]) -> String {
    const AGENT: &str = "an outside agent asks: whatever it proposes asks you, in every permission mode, and nothing is remembered";
    let asks: Vec<&str> = calls.iter().filter_map(|c| c.asks.as_deref()).collect();
    if asks.is_empty() { AGENT.into() } else { format!("{}; {AGENT}", asks.join("; ")) }
}

fn card_of(token: &TokenView, id: &str, reason: &str, calls: &[PCall]) -> ApprovalRequest {
    let risk = calls.iter().map(|c| c.risk).max().unwrap_or(Risk::Low);
    ApprovalRequest {
        request_id: uuid::Uuid::new_v4().to_string(),
        session_id: session_of(&token.id),
        call_id: calls[0].id.clone(),
        tool: if calls.len() == 1 { calls[0].tool.clone() } else { "proposal".into() },
        kind: ApprovalKind::Tool,
        input: json!(calls.iter().map(|c| json!({"tool": c.tool, "input": c.input})).collect::<Vec<_>>()),
        summary: format!("Agent {} asks: {}", token.name, calls.iter().map(|c| c.summary.as_str()).collect::<Vec<_>>().join("; ")),
        reason: card_reason(calls),
        risk,
        privileged: calls.iter().any(|c| c.privileged),
        destructive: calls.iter().any(|c| c.destructive),
        can_remember: false,
        rule_key: String::new(),
        preview: card_preview(calls),
        agent: Some(AgentAsk { name: token.name.clone(), reason: reason.to_string(), token_id: token.id.clone(), proposal_id: id.to_string() }),
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: calls.iter().any(|c| c.widens),
    }
}

/// The card, and what the owner's answer does to the proposal: only the proposal's state changes, nothing runs.
fn watch_card(api: Arc<AgentApi>, id: String, token: TokenView, request: ApprovalRequest, cancel: CancellationToken) {
    let ttl = api.proposals.ttl();
    {
        let (api, id, cancel) = (api.clone(), id.clone(), cancel.clone());
        tokio::spawn(async move {
            tokio::select! {
                _ = tokio::time::sleep(ttl) => {
                    if api.proposals.transition(&id, &[State::PendingApproval, State::Approved], State::Expired, None) {
                        cancel.cancel();
                        api.changed();
                    }
                }
                _ = cancel.cancelled() => {}
            }
        });
    }
    tokio::spawn(async move {
        let (summary, request_id) = (request.summary.clone(), request.request_id.clone());
        let (decision, via, by) = api.agent.broker().request_answered(request, &cancel).await;
        let allowed = !matches!(decision, ApprovalDecision::Deny { .. });
        let (to, how) = match (&decision, via) {
            (ApprovalDecision::Deny { .. }, ApprovalVia::Timeout | ApprovalVia::Cancel) => (State::Expired, via.label()),
            (ApprovalDecision::Deny { .. }, _) => (State::Denied, via.label()),
            _ => (State::Approved, via.label()),
        };
        // Moved only while it waits: a revoked token or a past TTL got there first.
        api.proposals.transition(&id, &[State::PendingApproval], to, Some(how));
        if let Some(audit) = api.agent.audit() {
            let mut data = json!({"requestId": request_id, "proposalId": id, "token": token.name, "tool": "proposal", "summary": summary, "decision": if allowed { "allowOnce" } else { "deny" }, "via": how});
            kagent_core::audit::remote::answered(&mut data, by);
            if let Err(e) = audit.append(kagent_core::audit::AuditKind::Approval, &session_of(&token.id), data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        api.changed();
    });
}

/// The answer about a proposal; `kind` says which route it answers.
fn answer(w: &Wrap, p: &Proposal, kind: &str, waited: u64) -> Response {
    let results = |i: usize| p.results.get(i);
    let calls: Vec<Value> = p
        .calls
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut v = json!({"tool": c.tool, "summary": w.text(&c.summary), "risk": risk_word(c.risk), "destructive": c.destructive, "privileged": c.privileged, "preview": c.preview.as_ref().map(|t| w.text(t))});
            if let Some(r) = results(i) {
                let (text, cut) = wrap::cut(&r.output, ANSWER_BYTES / MAX_CALLS);
                v["status"] = json!(r.status);
                v["output"] = json!(w.text(text));
                v["outputCut"] = json!(cut);
            }
            v
        })
        .collect();
    let note = match p.state {
        State::PendingApproval => "The owner is asked in KAgent (the window, by voice or on Telegram). Nothing has changed. Do not try to approve it yourself or to reach the daemon another way: apply again later.",
        State::Approved => "The owner approved. Apply it to run it.",
        State::Denied => "The owner said no. Do not try the same change another way.",
        State::Expired => "Nobody answered in time: the proposal is void. Ask the user, then propose again.",
        State::Cancelled => "The token was revoked: the proposal is void.",
        State::Applying => "It runs now.",
        State::Applied => "Done. The change ids can be undone with `undo`, which asks the owner again.",
        State::Failed => "A call failed; the later ones did not run.",
    };
    w.ok(json!({
        "kind": kind, "proposalId": p.id, "status": p.state.word(), "via": p.via, "expiresAt": p.expires_at,
        "reason": w.text(&p.reason), "calls": calls, "changeIds": p.change_ids, "waitedSec": waited, "note": note,
    }))
}

/// Make a proposal of the calls and raise its card.
async fn make(api: &Arc<AgentApi>, token: &TokenView, reason: &str, raw: Vec<RawCall>) -> AgentResult<Response> {
    if raw.is_empty() || raw.len() > MAX_CALLS {
        return Err(AgentError::invalid(format!("a proposal has one to {MAX_CALLS} calls")));
    }
    if api.agent.permissions().mode() == kagent_core::permission::PermissionMode::ReadOnly {
        return Err(AgentError::refused("KAgent is in read-only mode: no change is possible, proposals included"));
    }
    if api.proposals.open_of(&token.id) >= MAX_OPEN {
        return Err(AgentError(StatusCode::TOO_MANY_REQUESTS, "too_many_proposals", format!("{MAX_OPEN} proposals of this token wait already: apply or wait for them first")));
    }
    let mut calls = Vec::new();
    for c in raw {
        calls.push(prepare(api, token, c).await?);
    }
    let id = format!("p_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let request = card_of(token, &id, reason, &calls);
    let (now, cancel) = (Utc::now(), CancellationToken::new());
    let proposal = Proposal {
        id: id.clone(),
        token_id: token.id.clone(),
        token_name: token.name.clone(),
        reason: reason.to_string(),
        calls,
        created_at: now,
        expires_at: now + chrono::Duration::from_std(api.proposals.ttl()).unwrap_or_default(),
        state: State::PendingApproval,
        via: None,
        results: vec![],
        change_ids: vec![],
        request_id: request.request_id.clone(),
        cancel: cancel.clone(),
    };
    api.proposals.insert(proposal.clone());
    watch_card(api.clone(), id, token.clone(), request, cancel);
    api.changed();
    Ok(answer(&api.wrap(), &proposal, "proposal", 0))
}

/// `POST /api/agent/propose {reason, calls: [{tool, input}]}`.
pub async fn propose(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>, body: Bytes) -> AgentResult<Response> {
    let input: ProposeIn = parse(&body, "a proposal is {reason, calls: [{tool, input?}]}")?;
    make(&api, &caller.0, &reason_of(&input.reason)?, input.calls).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UndoIn {
    change_id: String,
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /api/agent/undo {changeId, reason?}`: the undo of a change made through this token is a proposal of its own.
pub async fn undo(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>, body: Bytes) -> AgentResult<Response> {
    let input: UndoIn = parse(&body, "an undo is {changeId, reason?}")?;
    let Some(services) = api.agent.services() else {
        return Err(AgentError(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "the change journal is not available".into()));
    };
    // Another token's change, the owner's, and one that does not exist answer the same, so an id says nothing.
    let change = services.journal.get(&input.change_id).ok().filter(|c| c.session_id == session_of(&caller.0.id)).ok_or_else(|| AgentError::not_found("no such change of this token"))?;
    if change.undo.is_none() || change.status != kagent_core::journal::ChangeStatus::Applied {
        return Err(AgentError::invalid("that change cannot be undone (it has no undo, or it was undone already)"));
    }
    let reason = reason_of(input.reason.as_deref().unwrap_or("undo my change"))?;
    make(&api, &caller.0, &reason, vec![RawCall { tool: "undo_change".into(), input: Some(json!({"change_id": input.change_id})) }]).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ApplyIn {
    proposal_id: String,
    #[serde(default)]
    wait_sec: Option<u64>,
}

/// `GET /api/agent/proposals/:id`: where it stands (to poll).
pub async fn get_proposal(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> AgentResult<Response> {
    moved(&api, api.proposals.expire_due(Utc::now()));
    let p = api.proposals.get_for(&id, &caller.0.id).ok_or_else(|| AgentError::not_found("no such proposal of this token"))?;
    Ok(answer(&api.wrap(), &p, "proposal", 0))
}

fn moved(api: &AgentApi, ids: Vec<String>) {
    if !ids.is_empty() {
        api.changed();
    }
}

/// `POST /api/agent/apply {proposalId, waitSec?}`: takes the id and nothing else. The result once the owner approved.
pub async fn apply(Extension(api): Extension<Arc<AgentApi>>, Extension(caller): Extension<Caller>, body: Bytes) -> AgentResult<Response> {
    let input: ApplyIn = parse(&body, "an apply is {proposalId, waitSec?}: the calls are the ones that were proposed")?;
    let wait = input.wait_sec.unwrap_or(DEFAULT_WAIT).min(MAX_WAIT);
    let (id, token_id) = (input.proposal_id, caller.0.id.clone());
    let started = Instant::now();
    let deadline = started + Duration::from_secs(wait);
    loop {
        moved(&api, api.proposals.expire_due(Utc::now()));
        let p = api.proposals.get_for(&id, &token_id).ok_or_else(|| AgentError::not_found("no such proposal of this token"))?;
        match p.state {
            State::Approved => {
                let Some(_place) = api.limits.start_call(&token_id) else {
                    return Ok(AgentError::rate_limited(2, &format!("{} calls at once", api.limits.concurrent)));
                };
                if api.proposals.transition(&id, &[State::Approved], State::Applying, None) {
                    api.changed();
                    run(&api, &caller.0, p).await;
                }
            }
            State::PendingApproval | State::Applying if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(150)).await,
            _ => return Ok(answer(&api.wrap(), &p, "apply", started.elapsed().as_secs())),
        }
    }
}

/// The calls of an approved proposal, in order, exactly as stored; the first that fails stops the rest.
async fn run(api: &Arc<AgentApi>, token: &TokenView, p: Proposal) {
    let session = session_of(&token.id);
    let mut results = Vec::new();
    let mut state = State::Applied;
    for pc in &p.calls {
        // The settings can have changed since the owner said yes: what is not allowed now does not run.
        let current = api.tokens.get(&token.id);
        let refusal = match &current {
            None => Some("the token was revoked".to_string()),
            Some(t) if !allow::Policy::of(&api.settings.read().unwrap(), t).may_propose(&pc.tool) => Some("this token may not propose that any more".to_string()),
            _ if allow::touches(&pc.input, &allow::kagent_folders()) => Some("a path inside KAgent's own folders".to_string()),
            _ => None,
        };
        if let Some(why) = refusal {
            results.push(CallResult { tool: pc.tool.clone(), status: "refused".into(), output: format!("not executed: {why}") });
            state = State::Failed;
            break;
        }
        let call = ToolCall { id: pc.id.clone(), name: pc.tool.clone(), input: pc.input.clone() };
        let privilege = api.settings.read().unwrap().privilege_method();
        let who = AgentCaller { name: token.name.clone(), reason: p.reason.clone(), preapproved: true, no_card: false };
        let (msg, status) = api.agent.execute_agent_call_as(&session, &call, &CancellationToken::new(), privilege, who).await;
        results.push(CallResult { tool: pc.tool.clone(), status: format!("{status:?}").to_lowercase(), output: msg.content });
        if status.is_failure() {
            state = State::Failed;
            break;
        }
    }
    let ids = |call: &str| -> Vec<String> { api.agent.services().map(|s| s.journal.list(500).into_iter().filter(|c| c.call_id == call).map(|c| c.id).collect()).unwrap_or_default() };
    let change_ids = p.calls.iter().flat_map(|c| ids(&c.id)).collect();
    api.proposals.finish(&p.id, state, results, change_ids);
    api.changed();
}
