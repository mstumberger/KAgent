//! A side question (side-question.md): a question about the open conversation, answered beside it. The request is the conversation's own
//! up to its last message, then the question, so that a provider's prompt cache is read. Nothing of it enters the conversation, and
//! nothing here changes what a turn that runs at the same moment works with.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::spend::rules::{self, Judge, Verdict};
use super::spend::{Charge, Priced, SpendCtx};
use super::state::SessionState;
use super::Agent;
use crate::context::NO_RESULT;
use crate::model::{CallSource, ModelDelta, ModelOptions, ModelRequest, RequestLayout, CALL_PROJECT, CALL_SOURCE};
use crate::protocol::{AgentEvent, Message, Role, Via};
use crate::session::SessionOrigin;
use crate::tool::ToolSpec;

/// The room an answer needs in the window.
const ANSWER_TOKENS: u64 = 2_048;
/// An answer that has not begun by then failed. Long, since a local model may first finish the turn's request.
const BEGIN_LIMIT: Duration = Duration::from_secs(300);
/// The answer so far is sent at most this often.
const SEND_EVERY: Duration = Duration::from_millis(100);
/// While it is written, the last unfinished word is held back (a key could stand there in part), at most this much of it.
const HOLD_BACK: usize = 512;
const RUNNING_CALL: &str = "still running";
const FRAME: &str = "[side question] The owner asks this beside the conversation. Answer it from what is above, briefly, in the owner's language. \
Do not go on with the work and call no tool. If the answer is not above, say so.";

/// What the last request of a conversation had in front of its messages, kept so that a side question sends the same.
struct Sent {
    /// The conversation's choice (a model or a route) that led to `model_ref`.
    chosen: String,
    model_ref: String,
    system: String,
    system_static: usize,
    tools: Vec<ToolSpec>,
    options: ModelOptions,
    context_tokens: usize,
}

/// A price the owner was told and has not answered yet (side-question.md section 5).
struct Offered {
    model: String,
    tokens: u64,
    estimate: i64,
    currency: String,
}

#[derive(Default)]
pub(crate) struct SideState {
    /// By session: the choice its running or last turn began with.
    chosen: Mutex<HashMap<String, String>>,
    sent: Mutex<HashMap<String, Arc<Sent>>>,
    /// By session: the side question that runs.
    running: Arc<Mutex<HashMap<String, (String, CancellationToken)>>>,
    /// By session: the price its last side question was answered with.
    offered: Mutex<HashMap<String, Offered>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SideStatus {
    Writing,
    Done,
    Stopped,
    Failed,
}

/// A side question that was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SideStarted {
    pub side_id: String,
    pub model: String,
    /// A model on this machine whose turn runs now: it may answer that first.
    pub waits: bool,
}

/// Why nothing was sent.
#[derive(Debug)]
pub enum SideError {
    Refused(String),
    /// Over the ask line of the spend guard: the owner sees the price first.
    Cost { estimate_micro: i64, currency: String, tokens: u64 },
    Other(anyhow::Error),
}

/// The place of the one side question of a session; free again when it is dropped.
struct Slot {
    all: Arc<Mutex<HashMap<String, (String, CancellationToken)>>>,
    session: String,
    id: String,
    cancel: CancellationToken,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut all = self.all.lock().unwrap();
        if all.get(&self.session).is_some_and(|(id, _)| *id == self.id) {
            all.remove(&self.session);
        }
    }
}

/// A call whose turn still runs has no result yet; the repair of the history says "interrupted", which is false here.
fn say_still_running(messages: &mut [Message]) {
    for m in messages.iter_mut().rev().take_while(|m| m.role != Role::Assistant) {
        if m.role == Role::Tool && m.content == NO_RESULT {
            m.content = RUNNING_CALL.into();
            m.is_error = false;
        }
    }
}

/// `text` up to its last finished word.
fn finished_words(text: &str) -> &str {
    let mut at = text.rfind(char::is_whitespace).unwrap_or(0).max(text.len().saturating_sub(HOLD_BACK));
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    &text[..at]
}

impl Agent {
    /// The choice a turn of `session_id` begins with, before a route is walked.
    pub(super) fn side_chosen(&self, session_id: &str, model_ref: &str) {
        self.side.chosen.lock().unwrap().insert(session_id.into(), model_ref.into());
    }

    /// Keep what stands in front of the messages of `request`. One without tools (a turn's last request) does not replace one with
    /// tools: the next request of the conversation has them again.
    pub(super) fn keep_sent(&self, session_id: &str, request: &ModelRequest, context_tokens: usize) {
        let chosen = self.side.chosen.lock().unwrap().get(session_id).cloned().unwrap_or_default();
        let mut all = self.side.sent.lock().unwrap();
        if request.tools.is_empty() && all.get(session_id).is_some_and(|s| s.model_ref == request.model_ref && !s.tools.is_empty()) {
            return;
        }
        let sent = Sent {
            chosen,
            model_ref: request.model_ref.clone(),
            system: request.system.clone(),
            system_static: request.layout.system_static,
            tools: request.tools.clone(),
            options: ModelOptions { response_schema: None, ..request.options.clone() },
            context_tokens,
        };
        all.insert(session_id.into(), Arc::new(sent));
    }

    pub(super) fn side_forget(&self, session_id: &str) {
        self.side.sent.lock().unwrap().remove(session_id);
        self.side.chosen.lock().unwrap().remove(session_id);
        self.side.offered.lock().unwrap().remove(session_id);
        if let Some((_, cancel)) = self.side.running.lock().unwrap().get(session_id) {
            cancel.cancel();
        }
    }

    pub(super) fn side_stop_all(&self) {
        self.side.running.lock().unwrap().values().for_each(|(_, cancel)| cancel.cancel());
    }

    /// Stop side question `side_id`; false when it is over.
    pub fn side_stop(&self, session_id: &str, side_id: &str) -> bool {
        let all = self.side.running.lock().unwrap();
        let found = all.get(session_id).filter(|(id, _)| id == side_id);
        found.inspect(|(_, cancel)| cancel.cancel()).is_some()
    }

    fn side_slot(&self, session_id: &str) -> Result<Slot, SideError> {
        let mut all = self.side.running.lock().unwrap();
        if all.contains_key(session_id) {
            return Err(SideError::Refused("A side question of this conversation runs already.".into()));
        }
        let (id, cancel) = (format!("side_{}", uuid::Uuid::new_v4().simple()), CancellationToken::new());
        all.insert(session_id.into(), (id.clone(), cancel.clone()));
        Ok(Slot { all: self.side.running.clone(), session: session_id.into(), id, cancel })
    }

    /// What stands in front of the messages: that of the last request while the conversation's choice of a model is the same, else
    /// what the next request would have.
    async fn side_fixed(&self, session_id: &str, state: &SessionState, project: Option<&str>) -> Result<Arc<Sent>, SideError> {
        let (config, system, tools) = self.next_fixed(session_id, state).await;
        if let Some(sent) = self.side.sent.lock().unwrap().get(session_id).filter(|s| s.chosen == config.model_ref) {
            return Ok(sent.clone());
        }
        let mut sent = Sent {
            chosen: config.model_ref.clone(),
            model_ref: config.model_ref,
            system: system.to_string(),
            system_static: config.system_prompt.len(),
            tools,
            options: config.options,
            context_tokens: config.context_tokens,
        };
        if let Some(routes) = self.routes() {
            let ask = super::routes::WalkAsk { session_id, turn_id: "", model_ref: &sent.chosen, fallback_ref: "", unattended: false, project };
            let walk = routes.peek(&ask);
            match (walk.steps.into_iter().next(), walk.refuse) {
                (Some(first), _) => {
                    sent.model_ref = first.model_ref;
                    sent.context_tokens = first.context_tokens;
                    sent.options.max_output_tokens = first.max_output_tokens.or(sent.options.max_output_tokens);
                }
                (None, Some(why)) => return Err(SideError::Refused(why)),
                (None, None) => {}
            }
        }
        if sent.model_ref.trim().is_empty() {
            return Err(SideError::Refused("No chat model is selected: pick one in Settings -> Models -> Model settings.".into()));
        }
        Ok(Arc::new(sent))
    }

    /// The request of a side question, before the marks, and how many of its first messages are the summary. The session is only read.
    async fn side_request(&self, session_id: &str, state: &SessionState, sent: &Sent, running: bool, question: &str, cancel: &CancellationToken) -> (ModelRequest, usize) {
        let (mut messages, head, mut origin) = self.next_history_for(state, &sent.model_ref, sent.context_tokens, sent.options.replay_reasoning).await;
        // What the owner left out of this conversation stays out of a question about it (context.md).
        self.drop_left_out_memories(session_id, &mut messages, &mut origin.index);
        if running {
            say_still_running(&mut messages);
        }
        self.recall_rule(session_id, &mut messages, &mut origin.index);
        self.images_for_request(session_id, &mut messages, &sent.model_ref, cancel).await;
        let previous_end = self.known_end(session_id, &messages);
        messages.push(Message::user(format!("{FRAME}\n\n{question}")).with_via(Via::Text));
        let request = ModelRequest {
            model_ref: sent.model_ref.clone(),
            system: sent.system.clone(),
            messages,
            tools: sent.tools.clone(),
            options: sent.options.clone(),
            layout: RequestLayout { system_static: sent.system_static, previous_end },
        };
        (request, head)
    }

    /// The caps and the ask line (side-question.md section 5). `accept`: the price the owner said yes to.
    fn side_spend(&self, ctx: &SpendCtx, session_id: &str, model: &str, tokens: u64, accept: Option<i64>) -> Result<(), SideError> {
        // Whatever comes of this question, a price said for an earlier one is no longer the one the owner sees: it is not left behind
        // for a later "no" to be recorded against (a model without a price, a cap that stops).
        self.side.offered.lock().unwrap().remove(session_id);
        let Priced::Input(per_m) = ctx.source.price(model) else { return Ok(()) };
        let (caps, estimate) = (ctx.source.caps(), rules::input_cost(tokens, per_m));
        let spent = ctx.source.spent(&ctx.conversation);
        let cover = accept.map(|a| a.saturating_add(a / 5));
        let judge = |cover| rules::judge(&Judge { caps: &caps, estimate, spent, attended: true, cover, wrapping: true });
        match judge(cover) {
            Verdict::Stop(cap) => return Err(SideError::Refused(rules::side_stop_text(cap, &caps, spent, estimate))),
            Verdict::Ask | Verdict::StopUnattended => {
                let offered = Offered { model: model.into(), tokens, estimate, currency: caps.currency.clone() };
                self.side.offered.lock().unwrap().insert(session_id.into(), offered);
                return Err(SideError::Cost { estimate_micro: estimate, currency: caps.currency, tokens });
            }
            Verdict::Send | Verdict::Wrap(_) => {}
        }
        // Sent because the owner said yes: recorded like the card's answer.
        if judge(None) == Verdict::Ask {
            self.side_answered(session_id, &Offered { model: model.into(), tokens, estimate, currency: caps.currency }, "allowOnce");
        }
        Ok(())
    }

    /// The owner's answer to the price of a side question, in the audit log like the answer to the spend card.
    fn side_answered(&self, session_id: &str, price: &Offered, decision: &str) {
        let Some(audit) = &self.audit else { return };
        let mut data = json!({"tool": super::spend::card::SPEND_TOOL, "summary": "Side question", "model": price.model, "tokens": price.tokens, "estimateMicro": price.estimate, "currency": price.currency, "decision": decision});
        crate::audit::remote::answered(&mut data, crate::audit::remote::current());
        if let Err(e) = audit.append(crate::audit::AuditKind::Approval, session_id, data) {
            tracing::warn!("audit append failed: {e:#}");
        }
    }

    /// The owner said no to the price of the side question of `session_id` (Cancel, or the panel was closed): recorded with the
    /// figures the daemon gave, not with any the window sends. False when no price waits for an answer.
    pub fn side_decline(&self, session_id: &str) -> bool {
        let offered = self.side.offered.lock().unwrap().remove(session_id);
        offered.inspect(|price| self.side_answered(session_id, price, "deny")).is_some()
    }

    /// Ask `question` beside conversation `session_id`; the answer comes as `sideAnswer` events.
    pub async fn ask_side(self: &Arc<Self>, session_id: &str, question: &str, accept: Option<i64>) -> Result<SideStarted, SideError> {
        let state = self.state(session_id).await.map_err(SideError::Other)?;
        let project = {
            let meta = state.meta.lock().await;
            if matches!(meta.origin, SessionOrigin::Subagent | SessionOrigin::Run) || meta.coder.is_some() {
                return Err(SideError::Refused("A side question is asked in a conversation, not in the session of a subagent, a run or a coding agent.".into()));
            }
            meta.project.clone()
        };
        if state.messages.lock().await.is_empty() {
            return Err(SideError::Refused("The conversation is empty: there is nothing to ask about.".into()));
        }
        let slot = self.side_slot(session_id)?;
        let running = state.running.lock().unwrap().is_some();
        let sent = self.side_fixed(session_id, &state, project.as_deref()).await?;
        let ctx = self.spend_context(session_id, Via::Text).await;
        let local = |model: &str| ctx.as_ref().is_some_and(|c| c.source.price(model) == Priced::Free);
        let asked = state.asked.lock().unwrap().clone();
        let waits = running && local(&sent.model_ref);
        if waits && !asked.is_empty() && asked != sent.model_ref && local(&asked) {
            return Err(SideError::Refused("The running turn uses another local model: ask when it is done.".into()));
        }
        let (request, head) = CALL_PROJECT.scope(project.clone(), self.side_request(session_id, &state, &sent, running, question, &slot.cancel)).await;
        let tokens = self.view_of(session_id, &request, &sent.system.as_str().into(), head, sent.context_tokens).used;
        if sent.context_tokens > 0 && tokens + ANSWER_TOKENS > sent.context_tokens as u64 {
            return Err(SideError::Refused("The conversation is too long for a side question. /compact makes room.".into()));
        }
        if let Some(ctx) = &ctx {
            self.side_spend(ctx, session_id, &sent.model_ref, tokens, accept)?;
        }
        let request = self.marked(session_id, request);
        let started = SideStarted { side_id: slot.id.clone(), model: sent.model_ref.clone(), waits };
        let this = self.clone();
        tokio::spawn(async move { this.answer_side(slot, request, project, ctx).await });
        Ok(started)
    }

    /// The answer as the owner sees it: no stored key, no mark of the conversation's notes.
    fn side_clean(&self, session_id: &str, text: &str) -> String {
        let text = super::daemon_words::replace_mark(text, &self.note_mark(session_id), "").unwrap_or_else(|| text.to_string());
        let redact = self.services.as_ref().and_then(|s| s.redact.read().ok().and_then(|r| r.clone()));
        redact.map_or(text.clone(), |f| f(&text))
    }

    async fn answer_side(self: Arc<Self>, slot: Slot, request: ModelRequest, project: Option<String>, ctx: Option<SpendCtx>) {
        let (session_id, side_id, cancel) = (slot.session.clone(), slot.id.clone(), slot.cancel.clone());
        let send = |state: SideStatus, text: String, error: Option<String>, cost: Option<Charge>| {
            let _ = self.events.send(AgentEvent::SideAnswer { session_id: session_id.clone(), side_id: side_id.clone(), state, text, error, cost });
        };
        let model_ref = request.model_ref.clone();
        let (tx, mut rx) = mpsc::unbounded_channel::<ModelDelta>();
        let answer = CALL_SOURCE.scope(CallSource::Chat, CALL_PROJECT.scope(project, self.model.complete(request, tx, cancel.clone())));
        tokio::pin!(answer);
        let (mut text, mut begun, mut open) = (String::new(), false, true);
        let deadline = Instant::now() + BEGIN_LIMIT;
        let mut last = Instant::now() - SEND_EVERY;
        let ended = loop {
            tokio::select! {
                biased;
                () = cancel.cancelled() => break None,
                delta = rx.recv(), if open => match delta {
                    Some(ModelDelta::Text(chunk)) => {
                        begun = true;
                        text.push_str(&chunk);
                        if last.elapsed() >= SEND_EVERY {
                            last = Instant::now();
                            send(SideStatus::Writing, self.side_clean(&session_id, finished_words(&text)), None, None);
                        }
                    }
                    Some(ModelDelta::Reasoning(_)) => begun = true,
                    Some(ModelDelta::Status(_)) => {}
                    None => open = false,
                },
                r = &mut answer => break Some(r),
                () = tokio::time::sleep_until(deadline), if !begun => break Some(Err(anyhow::anyhow!("the model did not begin to answer within {} s", BEGIN_LIMIT.as_secs()))),
            }
        };
        drop(slot); // the next side question may come as soon as the last event is out
        match ended {
            None => send(SideStatus::Stopped, self.side_clean(&session_id, finished_words(&text)), None, None),
            Some(Err(e)) => send(SideStatus::Failed, self.side_clean(&session_id, &text), Some(self.side_clean(&session_id, &format!("{e:#}"))), None),
            Some(Ok(response)) => {
                let cost = self.spend_answered(ctx.as_ref(), &model_ref, &response.usage);
                // A call in the answer is never run (side-question.md section 2).
                match (response.text.trim(), response.tool_calls.first()) {
                    ("", Some(call)) => send(SideStatus::Done, format!("The model wanted to use {} to answer. Ask it in the conversation.", call.name), None, cost),
                    ("", None) => send(SideStatus::Failed, String::new(), Some("the model gave no answer".into()), cost),
                    (said, _) => send(SideStatus::Done, self.side_clean(&session_id, said), None, cost),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
