//! Tool execution for the agent loop: which tools are on offer, grouping, validation,
//! permission, the call itself, audit and events. Also the entry point for voice and
//! MCP callers.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::hooks::HookRefusal;
use super::rule_doors::DoorGate;
use super::{Agent, GroupGate};
use crate::permission::{AllowRule, ApprovalDecision, ApprovalKind, ApprovalRequest, Decision, Origin, PermissionMode};
use crate::protocol::{AgentEvent, Message, ToolCall, ToolCallStatus};
use crate::scheduler::parallel_groups;
use crate::tool::{CallAssessment, PrivilegeMethod, ResultKind, ToolContext};
use crate::util::{budget_output, normalize_input, truncate_str, validate_schema};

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
        let assessment = self.named(session_id, tool.assess(&input));
        // Every entry of the allow list applies from voice (allow-list.md section 9): a matched call is not asked out loud.
        let listed = self.listed_sync(session_id, call, &assessment, Origin::Voice);
        let engine_asks = matches!(self.permissions.evaluate_listed(session_id, &call.name, &assessment, Origin::Voice, listed.as_ref().map(|l| l.entry.as_str())), Decision::Ask { .. });
        let ask = engine_asks || (assessment.always_ask && !assessment.read_only);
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

    pub(crate) async fn execute_call_from(
        &self,
        session_id: &str,
        turn_id: &str,
        call: &ToolCall,
        cancel: &CancellationToken,
        privilege: PrivilegeMethod,
        origin: Origin,
    ) -> (Message, ToolCallStatus) {
        let started = Instant::now();
        let Some(tool) = self.tools.get(&call.name) else {
            let msg = format!("unknown tool '{}': no tool of that exact name exists in this daemon (looked up by its exact name). Available: {}", call.name, self.tool_names_for(session_id));
            return self.finish(session_id, turn_id, call, ToolCallStatus::Error, msg, started, "unknown tool".into(), origin);
        };
        if !self.tool_enabled(&call.name) {
            let msg = format!(
                "tool '{}' is disabled (group '{}' is off in settings). Available: {}",
                call.name,
                crate::tools::group_of(&call.name),
                self.tool_names_for(session_id)
            );
            return self.finish(session_id, turn_id, call, ToolCallStatus::Denied, msg, started, "disabled tool".into(), origin);
        }
        if let Some(why) = self.mark_refusal(session_id, call) { return self.finish(session_id, turn_id, call, ToolCallStatus::Denied, why, started, "the mark never leaves the conversation".into(), origin); }
        // A spoken request starts no worker, plan or run (factory.md section 4.1): refused before anything runs, declared or not.
        if let Some(why) = crate::permission::voice_work::refusal(&call.name, origin, turn_id == "live") {
            return self.finish(session_id, turn_id, call, ToolCallStatus::Denied, why.to_string(), started, "refused from voice".into(), origin);
        }
        // A tool offered per project (the code graph, mcp-client.md section 10.6) is refused in a session it is not offered to.
        if !self.offered_here(session_id, &call.name) {
            let msg = format!("tool '{}' is not offered in this conversation (it needs a project the owner allowed). Available: {}", call.name, self.tool_names_for(session_id));
            return self.finish(session_id, turn_id, call, ToolCallStatus::Denied, msg, started, "tool not offered here".into(), origin);
        }
        let contract = tool.contract().clone();
        let input = normalize_input(&contract.input_schema, call.input.clone());
        let call = ToolCall { input, ..call.clone() };
        // A root action from a place nobody watches is refused before anything else (priv-ops.md section 8).
        if let Some(why) = self.root_refusal(session_id, &call, &tool.assess(&call.input), origin).await {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, tool.assess(&call.input).summary, origin);
        }
        // What the card says may need a lookup (an event to move, an upgrade's simulation): done before `assess`, not after. A lookup
        // reaches outside too (calendar_change asks Google): behind a project's door it waits for the owner's click (routes.md 12.12).
        if matches!(self.door_gate(session_id, &call, turn_id == "live" || origin == Origin::Agent).await, DoorGate::Pass) {
            let lookup = self.lookup_ctx(session_id, &call.id, privilege, Duration::from_secs(20));
            let _ = tokio::time::timeout(Duration::from_secs(20), tool.prime_with(&call.input, &lookup)).await;
        }
        // A subagent's summary carries the name of its job (its approval card).
        let assessment = self.named(session_id, tool.assess(&call.input));
        // What the lookup found can make the call one only the owner, present, may confirm (a garage door): asked again with it.
        if assessment.owner_only || assessment.attended_only {
            if let Some(why) = self.root_refusal(session_id, &call, &assessment, origin).await {
                return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, assessment.summary, origin);
            }
        }
        // What a subagent's profile takes (agents.md section 2): enforced here, when the
        // call runs, so a tool the model remembered from elsewhere is refused too.
        if let Some(reason) = self.child_refusal(session_id, &call.name, &assessment) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, format!("not executed: {reason}"), started, assessment.summary, origin);
        }
        // A workflow worker writes only inside its task's write-set and actions (workflows.md section 25.6).
        if let Some(reason) = self.write_refusal(session_id, &call.name, &call.input, assessment.read_only) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, format!("not executed: {reason}"), started, assessment.summary, origin);
        }
        // A workflow worker's box (workflows.md section 29): root and the background in the sandbox, or no sandbox at all, end here.
        if let Some(reason) = self.box_refusal(session_id, &call.name, &call.input).await {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, reason, started, assessment.summary, origin);
        }
        let _ = self.events.send(AgentEvent::ToolCallStarted {
            session_id: session_id.into(),
            turn_id: turn_id.into(),
            call_id: call.id.clone(),
            name: call.name.clone(),
            input: call.input.clone(),
            summary: assessment.summary.clone(),
        });
        // A subagent's progress (steering.md section 2).
        self.live_start(session_id, &call.name, &call.input, &assessment.summary);
        if cancel.is_cancelled() {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Cancelled, "cancelled by user before running".into(), started, assessment.summary, origin);
        }
        let issues = validate_schema(&contract.input_schema, &call.input);
        if !issues.is_empty() {
            let msg = format!("invalid input for {}: {}. Fix the arguments and call again.", call.name, issues.join("; "));
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Error, msg, started, assessment.summary, origin);
        }

        // Hooks (hooks.md sections 1 and 4): `PreToolUse` after the schema check and before
        // `authorize`. It may end the call, ask for a card (`hook_ask`) or replace the input.
        let (mut call, mut assessment) = (call, assessment);
        let mut hook_ask = None;
        if let Err(refusal) = self.pre_tool_hook(session_id, &mut call, &mut assessment, &mut hook_ask, origin).await {
            let (status, msg) = match refusal {
                HookRefusal::Denied(reason) => {
                    let status = if cancel.is_cancelled() { ToolCallStatus::Cancelled } else { ToolCallStatus::Denied };
                    (status, format!("not executed: {reason}"))
                }
                HookRefusal::Invalid(msg) => (ToolCallStatus::Error, msg),
            };
            return self.finish(session_id, turn_id, &call, status, msg, started, assessment.summary, origin);
        }

        // A project's rule at every door (routes.md section 12.12): decided here, at execution, whatever the model was shown.
        let mut rule_ask: Option<String> = None;
        let mut rule_refusal: Option<String> = None;
        match self.door_gate(session_id, &call, turn_id == "live" || origin == Origin::Agent).await {
            DoorGate::Pass => {}
            DoorGate::Refuse(why) => return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, assessment.summary, origin),
            DoorGate::Ask { reason, refusal } => {
                // The owner's own click, once: never by voice, never remembered.
                assessment.unsayable = true;
                rule_ask = Some(reason);
                rule_refusal = Some(refusal);
            }
        }

        // The saved output of another conversation is not read (context.md section 4.7); the third identical read-only call of a
        // turn that twice had the same answer is not run (section 4.9).
        if let Some(why) = self.read_refusal(session_id, &call).await {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, assessment.summary, origin);
        }
        // A repeat of a call whose outcome is unknown waits for its lookup in this turn (agent-loop.md B.4): no card for it.
        let settles = tool.outcome(&call.input);
        if let Some(why) = self.outcome_refusal(session_id, turn_id, settles.as_ref(), &call) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::NotDone, why, started, assessment.summary, origin);
        }
        if let Some(note) = self.repeat_answer(session_id, turn_id, &call, assessment.read_only).await {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Ok, note, started, assessment.summary, origin);
        }
        // No fourth identical call with the same kind of result in a turn (agent-loop.md I.3): before the card and the precheck.
        if let Some(why) = self.same_call_refusal(session_id, turn_id, &call, assessment.read_only) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::NotDone, why, started, assessment.summary, origin);
        }

        // A subagent's whole write over a file it did not write (agents.md section 2b): destructive when no copy can be kept.
        let overwrite = self.overwrite_probe(session_id, &call).await;
        if let Some(probe) = &overwrite {
            assessment = super::children::overwrite::assess(probe, assessment);
        }

        let requested_timeout = call.input.get("timeout_ms").and_then(Value::as_u64);
        // A call that knows its own limit (an upgrade) keeps it: the tool's limit is for the others.
        let timeout_ms = assessment.timeout_ms.unwrap_or_else(|| requested_timeout.unwrap_or(contract.default_timeout_ms).min(contract.max_timeout_ms));
        let ctx = ToolContext {
            cancel: cancel.child_token(),
            timeout: Duration::from_millis(timeout_ms),
            privilege,
            max_output_bytes: contract.max_output_bytes,
            session_id: session_id.to_string(),
            call_id: call.id.clone(),
            services: self.services.clone(),
        };
        // What the tool refuses before anyone is asked (the root shell switched off): no card for a dead end.
        if let Some(why) = tokio::time::timeout(Duration::from_secs(20), tool.precheck(&call.input, &ctx)).await.ok().flatten() {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, assessment.summary, origin);
        }
        // The allow list of the shell tool (allow-list.md): matched on the call as it will run, after the hooks.
        let listed = self.listed_match(session_id, &call, &assessment, origin).await;
        let listed_id = listed.as_ref().map(|l| l.entry.as_str());
        // Dry run for the approval card, only when we are going to ask (the engine, or a hook).
        let preview = if hook_ask.is_some() || rule_ask.is_some() || matches!(self.permissions.evaluate_listed(session_id, &call.name, &assessment, origin, listed_id), Decision::Ask { .. }) {
            tokio::time::timeout(Duration::from_secs(20), tool.preview(&call.input, &ctx)).await.ok().flatten()
        } else {
            None
        };

        // The live model speaks its own questions: a root command it wrote is never confirmed on its words (priv-ops.md
        // section 8), so its card takes only a click.
        if turn_id == "live" && assessment.kagent_says {
            assessment.unsayable = true;
        }
        // A change of the network guard is confirmed by voice only in a live call, after KAgent's read-back and the owner's own
        // naming of the target (network-guard.md sections 13.4, 13.7): from a Brain turn of voice, or marked by the live path,
        // its card takes a click.
        if assessment.guard_action && (turn_id != "live" || self.take_click_only(&call.id)) {
            assessment.unsayable = true;
        }
        let listed = match self.authorize(session_id, &call, &assessment, preview, cancel, hook_ask, rule_ask.as_deref(), origin, listed.as_ref()).await {
            Ok(true) => listed,
            Ok(false) => None,
            Err(reason) => {
                let status = if cancel.is_cancelled() { ToolCallStatus::Cancelled } else { ToolCallStatus::Denied };
                // Refused at a door of a project's rule: one sentence that names the rule, never the content (routes.md section 12.12.2).
                let text = rule_refusal.unwrap_or_else(|| format!("not executed: {reason}"));
                return self.finish(session_id, turn_id, &call, status, text, started, assessment.summary, origin);
            }
        };

        // A read of a file range the session read before, whose result is still in the request in full (section 4.8).
        let probe = self.read_probe(&call);
        if let Some(text) = match &probe {
            Some(p) => self.unchanged_answer(session_id, p).await,
            None => None,
        } {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Ok, text, started, assessment.summary, origin);
        }

        // A call of the live voice model or of an outside agent has no turn of a provider model behind it: what a project's rule
        // lets into it is decided without a scope (routes.md section 12.11), never with the session's last turn's.
        let unscoped = turn_id == "live" || origin == Origin::Agent;
        // A run the allow list allowed goes to the shell tool in a task-local: the model's input cannot set it.
        // A workflow worker's box goes with the call (workflows.md section 29): the shell runs in it, the file tools are confined by it.
        let wbox = self.worker_box(session_id);
        // The target is looked at again right before the write: a file created, swapped or made a link while the card waited is not
        // written blind (agents.md section 2b).
        // What that look judged goes with the call to the write, which refuses any other file (`tools/change/judged.rs`).
        let mut judged = None;
        if let Some(probe) = &overwrite {
            if self.overwrite_probe(session_id, &call).await.as_ref() != Some(probe) {
                return self.finish(session_id, turn_id, &call, ToolCallStatus::NotDone, super::children::overwrite::CHANGED.into(), started, assessment.summary, origin);
            }
            judged = Some(probe.judged());
        }
        let scope = crate::tools::change::judged::Scope::new(judged);
        let run = crate::tools::change::judged::JUDGED.scope(scope.clone(), tool.call(call.input.clone(), ctx.clone()));
        let run = crate::allowlist::LISTED.scope(listed, crate::content_rule::UNSCOPED.scope(unscoped, crate::sandbox::worker::CURRENT.scope(wbox, run)));
        let outcome = tokio::select! {
            r = run => Some(r),
            // A timed-out call is cancelled too: a write still waiting on a blocking thread then does not start (tools.md section 4).
            _ = tokio::time::sleep(Duration::from_millis(timeout_ms + 2_000)) => { ctx.cancel.cancel(); None }
            _ = cancel.cancelled() => { ctx.cancel.cancel(); None }
        };
        let (status, content) = match outcome {
            Some(Ok(out)) => (
                match out.kind {
                    ResultKind::NotDone => ToolCallStatus::NotDone,
                    ResultKind::Shown => ToolCallStatus::Shown,
                    ResultKind::Partial => ToolCallStatus::Partial,
                    ResultKind::UnknownOutcome => ToolCallStatus::UnknownOutcome,
                    ResultKind::Incomplete => ToolCallStatus::Incomplete,
                    _ if out.is_error => ToolCallStatus::Error,
                    _ => ToolCallStatus::Ok,
                },
                out.content,
            ),
            Some(Err(e)) => (ToolCallStatus::Error, format!("error: {e:#}")),
            None if cancel.is_cancelled() => (ToolCallStatus::Cancelled, "cancelled by user".into()),
            None => (ToolCallStatus::Error, format!("timed out after {timeout_ms} ms")),
        };
        let (status, content) = self.outcome_after(session_id, turn_id, settles.as_ref(), &call, (status, content), assessment.read_only);
        if let Some(probe) = &overwrite {
            self.overwrite_done(session_id, probe, status, scope.written());
        }
        // Token guard (token-guard.md): the daemon's redactor takes its API token out of the
        // output, whatever a tool read it from (a file, the journal, a browser profile on disk).
        let redact = |text: String| match self.services.as_ref().and_then(|s| s.redact.read().ok().and_then(|r| r.clone())) {
            Some(redact) => redact(&text),
            None => text,
        };
        // A big result is saved whole (after the redaction) and the model gets a preview and a pointer (context.md section 4.7).
        let saved = if self.saves_result(&call, &contract, content.len()) {
            let whole = redact(content.clone());
            self.save_result(session_id, &call, &whole)
        } else {
            None
        };
        let content = match saved {
            Some(preview) => preview,
            None => redact(budget_output(&content, contract.max_output_bytes)),
        };
        let succeeded = status == ToolCallStatus::Ok;
        if succeeded {
            if let Some(probe) = probe {
                self.note_read(session_id, probe, &call.id, content.len());
            }
            if assessment.read_only {
                self.note_output(session_id, turn_id, &call, &content);
            }
        }
        if !assessment.read_only {
            self.changed_something(session_id);
        }
        let (is_error, duration_ms) = (status.is_failure(), started.elapsed().as_millis() as u64);
        let done = self.finish(session_id, turn_id, &call, status, content.clone(), started, assessment.summary, origin);
        // Hooks (hooks.md section 1): `PostToolUse` after the tool returned.
        self.post_tool_hook(session_id, &call, &content, is_error, duration_ms).await;
        done
    }

    /// Ask the broker for `call` (hooks.md section 3 for `hook_ask`: what the engine
    /// would allow gets its card too, and a hook is never satisfied by a remembered rule).
    /// `Ok(true)`: the allow list allowed it without a card (allow-list.md section 1).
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
    ) -> Result<bool, String> {
        // A call the owner approved as a proposal (agent-integration.md section 5): the engine can still refuse it, but he
        // is not asked a second time, unless a hook of his own asks.
        let caller = self.callers.get(&call.id);
        if caller.as_ref().is_some_and(|c| c.preapproved) && hook_ask.is_none() && rule_ask.is_none() {
            return match self.permissions.evaluate_from(session_id, &call.name, assessment, origin) {
                Decision::Deny { reason } => Err(reason),
                _ => Ok(false),
            };
        }
        // A hook's `ask` gets its card where the engine would allow the call (hooks.md
        // section 3). The other way round a hook relaxes nothing: a denial stays one.
        let decision = self.permissions.evaluate_listed(session_id, &call.name, assessment, origin, listed.map(|l| l.entry.as_str()));
        // Full control (full-control.md section 2.1): a destructive call confined to the
        // conversation's project folder runs without a card, for the agent and for its
        // subagents alike. It never overturns a denial, an override `ask`, a hook of the
        // owner's, a root action, a call that asks in every mode (`full_asks`: an install next to a confined `rm`, security review 1
        // of #309), or any origin but the chat.
        if matches!(decision, Decision::Ask { .. })
            && !assessment.full_asks
            && self.permissions.mode() == PermissionMode::Full
            && origin == Origin::Chat
            && !assessment.privileged
            && !assessment.root_action
            && assessment.destructive
            && hook_ask.is_none()
            && rule_ask.is_none()
        {
            // The project of the conversation, or of its parent: a subagent inherits the
            // parent's folder, but a child made before the folder was attached has none
            // of its own, and the parent's is the one that counts for it.
            let mut project = None;
            if let Ok(meta) = self.store.meta(session_id).await {
                project = meta.project.clone();
                if project.is_none() {
                    if let Some(parent) = meta.parent {
                        if let Ok(pm) = self.store.meta(&parent).await {
                            project = pm.project;
                        }
                    }
                }
            }
            if let Some(project) = project {
                if crate::permission::full::confined(call, Path::new(&project)) {
                    tracing::info!(session = session_id, tool = call.name, "full control: destructive call confined to the project {project}: {}", assessment.summary);
                    return Ok(false);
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
                (None, None) => return Ok(self.listed_allowed(call, &why, listed)),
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
        };
        let can_remember = request.can_remember;
        let (request_id, request_summary, request_reason) = (request.request_id.clone(), request.summary.clone(), request.reason.clone());
        let (decision, via) = self.broker.request_via(request, cancel).await;
        if let Some(audit) = &self.audit {
            let data = serde_json::json!({
                "requestId": request_id,
                "callId": call.id,
                "tool": call.name,
                "summary": request_summary,
                "reason": request_reason,
                "decision": decision.label(),
                "via": via.label(),
            });
            if let Err(e) = audit.append(crate::audit::AuditKind::Approval, session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        match decision {
            // By voice there is no "for this conversation" to say: a yes to a call that only reads is that allowance
            // (coders.md section 4), so the next plan run of the same profile and project does not ask again.
            ApprovalDecision::AllowOnce if assessment.research && can_remember && origin == Origin::Voice && via == crate::permission::ApprovalVia::Voice => {
                self.permissions.add_session_rule(session_id, AllowRule { tool: call.name.clone(), prefix: assessment.rule_key.clone() });
                Ok(false)
            }
            ApprovalDecision::AllowOnce => Ok(false),
            ApprovalDecision::AllowSession => {
                if can_remember {
                    self.permissions.add_session_rule(session_id, AllowRule {
                        tool: call.name.clone(),
                        prefix: assessment.rule_key.clone(),
                    });
                }
                Ok(false)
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
                Ok(false)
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
                Ok(false)
            }
            ApprovalDecision::Deny { reason } => {
                Err(reason.unwrap_or_else(|| "the user denied this action".into()))
            }
            // An answer belongs to a question card (`ask_owner`), never to a tool call; whoever
            // sent one here meant to allow the call.
            ApprovalDecision::Answer { .. } => Ok(false),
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
                "input": crate::audit::redact_input(&call.input),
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
