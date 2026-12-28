//! Tool execution for the agent loop: which tools are on offer, grouping, validation,
//! permission, the call itself, audit and events. Also the entry point for voice and
//! MCP callers.

mod execute;

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::rule_doors::DoorGate;
use super::{Agent, GroupGate};
use crate::permission::{AllowRule, ApprovalDecision, ApprovalKind, ApprovalRequest, Decision, Origin, PermissionMode};
use crate::protocol::{AgentEvent, Message, ToolCall, ToolCallStatus};
use crate::scheduler::parallel_groups;
use crate::tool::{CallAssessment, PrivilegeMethod};
use crate::util::{normalize_input, truncate_str};

/// How a call got past `authorize`.
pub(super) enum Passed {
    /// An entry of the allow list allowed it without a card (allow-list.md section 1).
    Listed,
    /// No card was raised.
    Unasked,
    /// A card was answered with a yes. `signed`: by the owner's click at the machine, or by a phone's Step-up.
    Answered { signed: bool },
}

impl Agent {
    /// Put a tool group behind a switch read at every check (an integration that is off: its tools are neither offered nor run).
    pub fn set_group_gate(&self, group: &'static str, on: GroupGate) {
        let mut gates = self.group_gates.lock().unwrap();
        gates.retain(|(g, _)| *g != group);
        gates.push((group, on));
    }

    /// Restrict which tool groups are advertised to the model (tool budget).
    pub fn set_tool_groups(&self, groups: Option<Vec<String>>) {
        *self.tool_groups.lock().unwrap() = groups;
    }

    /// Whether a tool may run: it must belong to an enabled group (an empty or unset
    /// list means all groups). Hidden tools are also refused, so a model cannot call a
    /// disabled tool it learned about earlier in the conversation.
    pub fn tool_enabled(&self, name: &str) -> bool {
        // The tools of an MCP server are not in `toolGroups`: their source says (the master switch, the server, the tool).
        if crate::tools::is_mcp(name) {
            return self.tools.source().is_some_and(|s| s.enabled(name));
        }
        // A group behind an integration's switch (home-assistant.md section 1): off, its tools are neither offered nor run.
        let group = crate::tools::group_of(name);
        if self.group_gates.lock().unwrap().iter().any(|(g, on)| *g == group && !on()) {
            return false;
        }
        match self.tool_groups.lock().unwrap().as_ref() {
            Some(groups) if !groups.is_empty() => groups.iter().any(|g| g == crate::tools::group_of(name)),
            _ => true,
        }
    }

    /// Tool specs the model may see (enabled groups only). Used by voice and MCP.
    pub fn advertised_specs(&self) -> Vec<crate::tool::ToolSpec> {
        self.advertised_tools()
    }

    /// No session named: every enabled tool, whatever a restricted session would lose.
    pub(super) fn advertised_tools(&self) -> Vec<crate::tool::ToolSpec> {
        self.tools_for("")
    }

    /// Run a batch of calls of the chat: assess, group, then execute group by group.
    pub async fn execute_calls(&self, session_id: &str, turn_id: &str, calls: &[ToolCall], cancel: &CancellationToken, privilege: PrivilegeMethod) -> Vec<Message> {
        self.execute_calls_from(session_id, turn_id, calls, cancel, privilege, Origin::Chat).await
    }

    /// `execute_calls` for calls of this origin (the turn's `via`).
    pub(crate) async fn execute_calls_from(
        &self,
        session_id: &str,
        turn_id: &str,
        calls: &[ToolCall],
        cancel: &CancellationToken,
        privilege: PrivilegeMethod,
        origin: Origin,
    ) -> Vec<Message> {
        self.execute_calls_with_status(session_id, turn_id, calls, cancel, privilege, origin).await.into_iter().map(|(m, _)| m).collect()
    }

    /// `execute_calls_from` with the status of each call (a refusal is counted by it, not by its words: context.md section 5).
    pub(crate) async fn execute_calls_with_status(
        &self,
        session_id: &str,
        turn_id: &str,
        calls: &[ToolCall],
        cancel: &CancellationToken,
        privilege: PrivilegeMethod,
        origin: Origin,
    ) -> Vec<(Message, ToolCallStatus)> {
        let safe: Vec<bool> = calls
            .iter()
            .map(|c| self.tools.get(&c.name).map(|t| t.assess(&c.input).concurrency_safe).unwrap_or(true))
            .collect();
        let mut results: Vec<Option<(Message, ToolCallStatus)>> = vec![None; calls.len()];
        for group in parallel_groups(&safe) {
            let futures = group.iter().map(|&i| self.execute_call_from(session_id, turn_id, &calls[i], cancel, privilege, origin));
            let outs = futures::future::join_all(futures).await;
            for (&i, done) in group.iter().zip(outs) {
                results[i] = Some(done);
            }
        }
        results.into_iter().map(|m| m.expect("every call has a result")).collect()
    }

    /// Let the tool look up what its question will say (`Tool::prime`), before `voice_gate`.
    pub async fn prime_call(&self, call: &ToolCall) {
        self.prime_call_as("", call, PrivilegeMethod::Sudo).await
    }

    /// `prime_call` with the context of the call (a lookup through the root helper uses `privilege`).
    pub async fn prime_call_as(&self, session_id: &str, call: &ToolCall, privilege: PrivilegeMethod) {
        let Some(tool) = self.tools.get(&call.name) else { return };
        // Not behind a project's door before the owner's click (routes.md section 12.12).
        if !session_id.is_empty() && !matches!(self.door_gate(session_id, call, true).await, DoorGate::Pass) {
            return;
        }
        let input = normalize_input(&tool.contract().input_schema, call.input.clone());
        let ctx = self.lookup_ctx(session_id, &call.id, privilege, Duration::from_secs(20));
        let _ = tokio::time::timeout(Duration::from_secs(20), tool.prime_with(&input, &ctx)).await;
    }

    /// Execute one call through validation, permission and the tool itself. Always
    /// returns a tool-result message. Also used by the live voice bridge.
    /// How a call that comes from voice is judged, without running anything: its
    /// assessment, and whether it must be confirmed first. That is when the permission
    /// engine would ask (a card), and also when the tool is `always_ask`: `full` lets
    /// those through in chat, but a voice model must never type into a terminal or
    /// change a setting on its own word (voice.md section 12). Hooks are not
    /// consulted: a hook that asks still raises its card when the call runs.
    pub fn voice_gate(&self, session_id: &str, call: &ToolCall) -> Option<(CallAssessment, bool)> {
        let tool = self.tools.get(&call.name)?;
        let input = normalize_input(&tool.contract().input_schema, call.input.clone());
        let assessment = self.named(session_id, tool.assess_for(&input, &self.site(session_id, &call.id, Origin::Voice)));
        // Every entry of the allow list applies from voice (allow-list.md section 9): a matched call is not asked out loud.
        let listed = self.listed_sync(session_id, call, &assessment, Origin::Voice);
        let engine_asks = matches!(self.permissions.evaluate_listed(session_id, &call.name, &assessment, Origin::Voice, listed.as_ref().map(|l| l.entry.as_str())), Decision::Ask { .. });
        // What is refused in every mode is not asked out loud first: the call goes on and gets its refusal.
        let ask = assessment.refuse.is_none() && (engine_asks || (assessment.always_ask && !assessment.read_only));
        Some((assessment, ask))
    }

    pub async fn execute_call(&self, session_id: &str, turn_id: &str, call: &ToolCall, cancel: &CancellationToken, privilege: PrivilegeMethod) -> (Message, ToolCallStatus) {
        // The live model's calls carry the turn id "live".
        let origin = if turn_id == "live" { Origin::Voice } else { Origin::Chat };
        self.execute_call_from(session_id, turn_id, call, cancel, privilege, origin).await
    }

    /// One call of an outside agent (the MCP server): `Origin::Agent` (permission.rs), its card is never
    /// rememberable and says where the call comes from, and its audit record carries the origin.
    pub async fn execute_agent_call(&self, session_id: &str, call: &ToolCall, cancel: &CancellationToken, privilege: PrivilegeMethod) -> (Message, ToolCallStatus) {
        self.execute_call_from(session_id, session_id, call, cancel, privilege, Origin::Agent).await
    }

    /// The project folder of the conversation, or of its parent: a subagent inherits the parent's folder, but a child made before the
    /// folder was attached has none of its own, and the parent's is the one that counts for it.
    pub(super) async fn project_folder(&self, session_id: &str) -> Option<String> {
        let meta = self.store.meta(session_id).await.ok()?;
        match (meta.project, meta.parent) {
            (Some(project), _) => Some(project),
            (None, Some(parent)) => self.store.meta(&parent).await.ok()?.project,
            (None, None) => None,
        }
    }

    /// Ask the broker for `call` (hooks.md section 3 for `hook_ask`: what the engine
    /// would allow gets its card too, and a hook is never satisfied by a remembered rule).
    #[allow(clippy::too_many_arguments)]
    async fn authorize(
        &self,
        session_id: &str,
        call: &ToolCall,
        assessment: &CallAssessment,
        preview: Option<String>,
        cancel: &CancellationToken,
        hook_ask: Option<String>,
        rule_ask: Option<&str>,
        origin: Origin,
        listed: Option<&crate::allowlist::ListedRun>,
    ) -> Result<Passed, String> {
        if let Some(why) = self.words_refusal(session_id, assessment, rule_ask.is_some()) {
            return Err(why);
        }
        // A call the owner approved as a proposal (agent-integration.md section 5): the engine can still refuse it, but he
        // is not asked a second time, unless a hook of his own asks.
        let caller = self.callers.get(&call.id);
        if caller.as_ref().is_some_and(|c| c.preapproved) && hook_ask.is_none() && rule_ask.is_none() {
            return match self.permissions.evaluate_from(session_id, &call.name, assessment, origin) {
                Decision::Deny { reason } => Err(reason),
                _ => Ok(Passed::Unasked),
            };
        }
        // A hook's `ask` gets its card where the engine would allow the call (hooks.md
        // section 3). The other way round a hook relaxes nothing: a denial stays one.
        let decision = self.permissions.evaluate_listed(session_id, &call.name, assessment, origin, listed.map(|l| l.entry.as_str()));
        // Full control (full-control.md section 2.1): a destructive call confined to the
        // conversation's project folder runs without a card, for the agent and for its
        // subagents alike. It never overturns a denial, an override `ask`, a hook of the
        // owner's, a root action, a call that asks in every mode (`full_asks`: an install next to a confined `rm`, security review 1
        // of #309), or any origin but the chat. Nor a phone's call: a destructive card needs its Step-up (remote.md section 9.2).
        if matches!(decision, Decision::Ask { .. })
            && crate::audit::remote::current().is_none()
            && !assessment.full_asks
            && self.permissions.mode() == PermissionMode::Full
            && origin == Origin::Chat
            && !assessment.privileged
            && !assessment.root_action
            && assessment.destructive
            && hook_ask.is_none()
            && rule_ask.is_none()
        {
            let project = self.project_folder(session_id).await;
            if let Some(project) = project {
                if crate::permission::full::confined(call, Path::new(&project)) {
                    tracing::info!(session = session_id, tool = call.name, "full control: destructive call confined to the project {project}: {}", self.without_credentials(&assessment.summary));
                    return Ok(Passed::Unasked);
                }
            }
        }
        // A door of a project's rule asks wherever the engine would allow (routes.md section 12.12.2), like a hook.
        let with_rule = |text: String| match rule_ask {
            Some(rule) => format!("{text}; {rule}"),
            None => text,
        };
        let reason = match decision {
            Decision::Allow { reason: why } => match (hook_ask.as_deref(), rule_ask) {
                (Some(reason), _) => with_rule(format!("a PreToolUse hook asks for your confirmation: {reason}")),
                (None, Some(rule)) => rule.to_string(),
                (None, None) => return Ok(if self.listed_allowed(call, &why, listed) { Passed::Listed } else { Passed::Unasked }),
            },
            Decision::Deny { reason } => return Err(reason),
            Decision::Ask { reason } => with_rule(match hook_ask.as_deref() {
                Some(hook) => format!("{reason}; a PreToolUse hook asks too: {hook}"),
                None => reason,
            }),
        };
        // A caller that may raise no card (a research run's token): what would ask is refused here, where the card would be raised.
        if caller.as_ref().is_some_and(|c| c.no_card) {
            return Err(format!("a research run raises no card ({reason})"));
        }
        let root_card = self.root_card(assessment, origin, rule_ask.is_some());
        let request = ApprovalRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.into(),
            call_id: call.id.clone(),
            tool: call.name.clone(),
            kind: ApprovalKind::Tool,
            input: call.input.clone(),
            // An outside agent's call says so on its card (permission.md: origin `agent`).
            summary: match (&caller, origin == Origin::Agent) {
                (Some(c), _) => format!("Agent {} asks: {}", c.name, assessment.summary),
                (None, true) => format!("{}{}", crate::permission::AGENT_SUMMARY_PREFIX, assessment.summary),
                (None, false) => assessment.summary.clone(),
            },
            reason,
            risk: assessment.risk,
            privileged: assessment.privileged,
            destructive: assessment.destructive,
            // A hook that asks is asked every time, and so is an outside agent's call: there is nothing to remember.
            can_remember: super::root_calls::rememberable(call, assessment, hook_ask.is_some() || rule_ask.is_some(), origin),
            rule_key: assessment.rule_key.clone(),
            preview,
            agent: caller.as_ref().map(|c| crate::permission::AgentAsk { name: c.name.clone(), reason: c.reason.clone(), token_id: String::new(), proposal_id: String::new() }),
            root_action: root_card.0,
            // A rule's card is the owner's click (routes.md section 12.12.2), or in `full` from voice his spoken yes; never
            // Telegram or a stored rule.
            voice_ok: root_card.1,
            click_only: rule_ask.is_some(),
            widens: assessment.signed_from_phone(),
        };
        let can_remember = request.can_remember;
        let (request_id, request_summary, request_reason) = (request.request_id.clone(), request.summary.clone(), request.reason.clone());
        let (decision, via, by) = self.broker.request_answered(request, cancel).await;
        self.answered_with_words(session_id, &decision, &by);
        let signed = via == crate::permission::ApprovalVia::Click && by.as_ref().is_none_or(|by| by.step_up);
        if let Some(audit) = &self.audit {
            let mut data = serde_json::json!({
                "requestId": request_id,
                "callId": call.id,
                "tool": call.name,
                "summary": request_summary,
                "reason": request_reason,
                "decision": decision.label(),
                "via": via.label(),
            });
            crate::audit::remote::answered(&mut data, by.clone());
            if let Err(e) = audit.append(crate::audit::AuditKind::Approval, session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        let allowed = match decision {
            // By voice there is no "for this conversation" to say: a yes to a call that only reads is that allowance
            // (coders.md section 4), so the next plan run of the same profile and project does not ask again.
            ApprovalDecision::AllowOnce if assessment.research && can_remember && origin == Origin::Voice && via == crate::permission::ApprovalVia::Voice => {
                self.permissions.add_session_rule_of(session_id, AllowRule { tool: call.name.clone(), prefix: assessment.rule_key.clone() }, by);
                Ok(())
            }
            ApprovalDecision::AllowOnce => Ok(()),
            ApprovalDecision::AllowSession => {
                if can_remember {
                    let rule = AllowRule { tool: call.name.clone(), prefix: assessment.rule_key.clone() };
                    self.permissions.add_session_rule_of(session_id, rule, by);
                }
                Ok(())
            }
            // The shell tool's Always makes the narrowest entry of the allow list, on the owner's click only.
            ApprovalDecision::AllowAlways if call.name == "shell" => {
                if can_remember && via == crate::permission::ApprovalVia::Click {
                    let command = call.input.get("command").and_then(Value::as_str).unwrap_or("");
                    match self.permissions.allow_list().remember(command) {
                        Ok(id) => tracing::info!("allow list: the owner's Always added {id}"),
                        Err(why) => tracing::info!("allow list: Always not remembered: {why}"),
                    }
                }
                Ok(())
            }
            ApprovalDecision::AllowAlways => {
                if can_remember {
                    self.permissions.add_rule(AllowRule {
                        tool: call.name.clone(),
                        prefix: assessment.rule_key.clone(),
                    });
                    if let Some(sink) = &self.on_rules_changed {
                        sink(self.permissions.rules());
                    }
                }
                Ok(())
            }
            ApprovalDecision::Deny { reason } => {
                Err(reason.unwrap_or_else(|| "the user denied this action".into()))
            }
            // An answer belongs to a question card (`ask_owner`), never to a tool call; whoever
            // sent one here meant to allow the call.
            ApprovalDecision::Answer { .. } => Ok(()),
        };
        // Asked again: the device may have gone out while the card waited.
        match allowed.is_ok().then(|| self.words_refusal(session_id, assessment, rule_ask.is_some())).flatten() {
            Some(why) => Err(why),
            None => allowed.map(|()| Passed::Answered { signed }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish(
        &self,
        session_id: &str,
        turn_id: &str,
        call: &ToolCall,
        status: ToolCallStatus,
        content: String,
        started: Instant,
        summary: String,
        origin: Origin,
    ) -> (Message, ToolCallStatus) {
        // What is refused or failed before the tool ran comes here directly, and the audit log keeps the input too.
        let (content, summary) = (self.without_credentials(&content), self.without_credentials(&summary));
        let allow_entry = self.permissions.allow_list().take_run(&call.id);
        if let Some(audit) = &self.audit {
            let output_sha256: String = {
                use sha2::Digest;
                let mut h = sha2::Sha256::new();
                h.update(content.as_bytes());
                h.finalize().iter().map(|b| format!("{b:02x}")).collect()
            };
            let mut data = serde_json::json!({
                "callId": call.id,
                "turnId": turn_id,
                "origin": origin.label(),
                "tool": call.name,
                "input": crate::redact::value(&crate::audit::redact_input(&call.input), &|t| self.without_credentials(t)),
                "status": format!("{status:?}").to_lowercase(),
                "summary": summary,
                "durationMs": started.elapsed().as_millis() as u64,
                "outputSha256": output_sha256,
            });
            // The name of the token of an outside agent (agent-integration.md section 4).
            if let Some(caller) = self.callers.get(&call.id) {
                data["originDetail"] = serde_json::json!(caller.name);
            }
            // The entry of the allow list that let it run without a card (allow-list.md section 1.3).
            if let Some(id) = allow_entry {
                data["allowEntry"] = serde_json::json!(id);
            }
            if let Err(e) = audit.append(crate::audit::AuditKind::ToolCall, session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        self.live_end(session_id, &call.name, &summary, status, &content);
        self.conduct_record(session_id, turn_id, call, status, &content);
        let _ = self.events.send(AgentEvent::ToolCallFinished {
            session_id: session_id.into(),
            turn_id: turn_id.into(),
            call_id: call.id.clone(),
            name: call.name.clone(),
            status,
            output: truncate_str(&content, 8_000).to_string(),
            duration_ms: started.elapsed().as_millis() as u64,
        });
        let is_error = status.is_failure();
        (Message::tool_result(call, self.without_mark(session_id, &call.name, content), is_error), status)
    }

}
