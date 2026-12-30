//! One tool call from the check to the result; moved from agent/calls.rs.

use std::time::{Duration, Instant};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::super::hooks::HookRefusal;
use super::super::rule_doors::DoorGate;
use super::super::Agent;
use super::Passed;
use crate::permission::{Decision, Origin};
use crate::protocol::{AgentEvent, Message, ToolCall, ToolCallStatus};
use crate::tool::{PrivilegeMethod, ResultKind, ToolContext};
use crate::util::{budget_output, normalize_input, validate_schema};

/// How long a tool's own check before the card may take.
const PRECHECK_LIMIT: Duration = Duration::from_secs(20);

impl Agent {
    /// One call, in the work folder of its conversation: where a command without a `cwd` runs, and where its paths are judged from.
    pub(crate) async fn execute_call_from(
        &self,
        session_id: &str,
        turn_id: &str,
        call: &ToolCall,
        cancel: &CancellationToken,
        privilege: PrivilegeMethod,
        origin: Origin,
    ) -> (Message, ToolCallStatus) {
        let folder = self.project_folder(session_id).await;
        crate::agent::hooks::protect::WORK_FOLDER.scope(folder, Box::pin(self.execute_in_folder(session_id, turn_id, call, cancel, privilege, origin))).await
    }

    async fn execute_in_folder(
        &self,
        session_id: &str,
        turn_id: &str,
        call: &ToolCall,
        cancel: &CancellationToken,
        privilege: PrivilegeMethod,
        origin: Origin,
    ) -> (Message, ToolCallStatus) {
        let started = Instant::now();
        // A session that is not loaded (a voice call after a restart) is read first.
        if let Err(why) = self.load_left_out(session_id).await {
            return self.finish(session_id, turn_id, call, ToolCallStatus::Denied, why.into(), started, "what is left out cannot be read".into(), origin);
        }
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
        // What the owner left out of the conversation (context.md section 10): not run, and nothing is looked up or asked.
        if let Some(why) = self.left_out_refusal(session_id, &call.name, &call.input) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why.to_string(), started, "left out of the conversation".into(), origin);
        }
        // The store of the security checks is no tool's to read or write (security-checks.md section 2).
        if let Some(why) = crate::agent::hooks::protect::seccheck_refusal(&call.name, &call.input) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, "the store of the security checks".into(), origin);
        }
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
        let assessment = self.named(session_id, tool.assess_for(&call.input, &self.site(session_id, &call.id, origin)));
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

        // A hook may have rewritten the input: a skill left out is not loaded through it.
        if let Some(why) = self.left_out_refusal(session_id, &call.name, &call.input) {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why.to_string(), started, assessment.summary, origin);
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
            assessment = super::super::children::overwrite::assess(probe, assessment);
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
        // Refused in every permission mode (token-guard.md section 2): no card, whatever was allowed before.
        if let Some(why) = assessment.refuse.clone() {
            return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, assessment.summary, origin);
        }
        // What the tool refuses before anyone is asked (the root shell switched off): no card for a dead end.
        // A check that gives no answer in time is a refusal too: it may have been about to say no.
        let checked = tokio::time::timeout(PRECHECK_LIMIT, tool.precheck(&call.input, &ctx)).await;
        if let Some(why) = checked.unwrap_or_else(|_| Some(format!("not executed: the check of {} before it runs gave no answer in {} seconds, so nothing was run. Try again later, or tell the owner.", call.name, PRECHECK_LIMIT.as_secs()))) {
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
        let mut signed = false;
        let listed = match self.authorize(session_id, &call, &assessment, preview, cancel, hook_ask, rule_ask.as_deref(), origin, listed.as_ref()).await {
            Ok(Passed::Listed) => listed,
            Ok(Passed::Unasked) => None,
            Ok(Passed::Answered { signed: by_the_owner }) => {
                signed = by_the_owner;
                None
            }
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
                return self.finish(session_id, turn_id, &call, ToolCallStatus::NotDone, super::super::children::overwrite::CHANGED.into(), started, assessment.summary, origin);
            }
            judged = Some(probe.judged());
        }
        // No change without a record of it on disk (config.md section 6).
        if !(contract.read_only && assessment.read_only) {
            if let Err(why) = self.record_before(session_id, turn_id, &call, origin) {
                return self.finish(session_id, turn_id, &call, ToolCallStatus::Denied, why, started, assessment.summary, origin);
            }
        }
        let scope = crate::tools::change::judged::Scope::new(judged);
        let run = crate::tools::change::judged::JUDGED.scope(scope.clone(), tool.call(call.input.clone(), ctx.clone()));
        let run = crate::allowlist::LISTED.scope(listed, crate::content_rule::UNSCOPED.scope(unscoped, crate::sandbox::worker::CURRENT.scope(wbox, run)));
        // A tool that lets only the owner do a thing sees whether the phone behind the call signed it (remote.md section 9.2).
        let run = crate::audit::remote::answered_call(signed, run);
        let run = super::super::left_out::as_caller(self.left_out(session_id), run);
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
        // Token guard (token-guard.md section 3): the daemon's redactor takes every credential out of the output, whatever a tool read
        // it from, before the output is cut (a cut could leave a part too short to know).
        let content = self.without_credentials(&content);
        // A file or an output cannot fake a frame of the daemon's (tools.md section 1); every other text from outside has its own fence.
        let content = if matches!(call.name.as_str(), "read_file" | "shell") { crate::fence::plain_output(content) } else { content };
        // A big result is saved whole (after the redaction) and the model gets a preview and a pointer (context.md section 4.7).
        let saved = if self.saves_result(&call, &contract, content.len()) {
            self.save_result(session_id, &call, &content)
        } else {
            None
        };
        let content = match saved {
            Some(preview) => preview,
            None => budget_output(&content, contract.max_output_bytes),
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

    /// `text` without any credential KAgent knows (token-guard.md section 3); nothing else in it is touched, unlike `redacted`.
    pub(in crate::agent) fn without_credentials(&self, text: &str) -> String {
        match self.services.as_ref().and_then(|s| s.redact.read().ok().and_then(|r| r.clone())) {
            Some(redact) => redact(text),
            None => text.to_string(),
        }
    }
}
