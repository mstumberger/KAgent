//! The loop's side of compaction: the history of the next request (summarized, or
//! trimmed when a summary cannot be made), a compaction by hand, and the capacity path.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use tokio_util::sync::CancellationToken;

use crate::agent::context_detail::Origin;
use crate::agent::notice::{provider_key, provider_of, ErrorClass};
use crate::agent::state::SessionState;
use crate::agent::routes::RouteStep;
use crate::agent::{Agent, AgentConfig};
use crate::compact::{before_last_user, without_notes, is_capacity_error, is_unreachable_error, should_compact, stored_index, summarize_counted, summary_message, CompactError, CompactView, CompactionConfig, History, Plan, Step, Trigger, MIN_MANUAL_MESSAGES};
use crate::context::{self, sanitize_history, HistorySummary};
use crate::protocol::{AgentEvent, Message};

/// The stored messages, and the summary there is with the number of stored messages it covers.
async fn history_of(state: &SessionState) -> (Vec<Message>, Option<(String, usize)>) {
    let stored = state.messages.lock().await.clone();
    let meta = state.meta.lock().await;
    let summary = meta.summary.clone().filter(|s| !s.trim().is_empty()).map(|text| (text, meta.summary_upto.unwrap_or(0)));
    // An imported conversation that was never compacted: its first messages are the quote of another tool's history, one message
    // that says it is data (import.md section 3), never the raw foreign messages and never the system prompt.
    let quote = || {
        let imported = meta.imported.as_ref().filter(|i| i.messages > 0 && i.messages <= stored.len())?;
        Some((crate::session::imported::quote(&stored[..imported.messages], &imported.label), imported.messages))
    };
    let summary = summary.or_else(quote);
    (stored, summary)
}

impl Agent {
    /// The messages of the next model request (compaction.md sections 1, 4 and 6): the
    /// history is summarized or trimmed first. A failed summary trims instead. Old tool
    /// payloads are shortened (context.md section 4.3). With the messages: how many of the
    /// first ones are the summary (0 or 1), and where each came from (`Origin`).
    pub(crate) async fn request_history(
        &self,
        session_id: &str,
        turn_id: &str,
        state: &SessionState,
        config: &AgentConfig,
        budget_tokens: usize,
        cancel: &CancellationToken,
    ) -> anyhow::Result<(Vec<Message>, usize, Origin)> {
        let (mut stored, old) = history_of(state).await;
        // Reasoning that is not sent back is not counted either (a switch from a local model to a cloud one): local-models.md section 13E.3.
        if !config.options.replay_reasoning {
            stored.iter_mut().for_each(|m| m.reasoning = None);
        }
        let from = old.as_ref().map_or(0, |(_, upto)| *upto);
        let tail = sanitize_history(&stored[from.min(stored.len())..]);
        // A model with a price has its own lower line (compaction.md section 1).
        let compaction = self.compaction_for(&config.model_ref);
        let message_of = |text: &str, upto: usize| Message::user(summary_message(text, upto, config.context_tokens));
        let plan = should_compact(
            &History { summary: old.as_ref().map(|(text, upto)| message_of(text, *upto)).as_ref(), tail: &tail },
            &Trigger { compaction: compaction.clone(), context_tokens: config.context_tokens, budget_tokens, last_input_tokens: state.last_input_tokens.load(Ordering::Relaxed) },
        );
        let mut summary = old.as_ref().map(|(text, upto)| (text.clone(), *upto));
        if let Plan::Summarize { tail_cut } = plan {
            let upto = stored_index(&stored, from, &tail, tail_cut);
            match self.summarize_into((session_id, Some(turn_id)), state, &config.model_ref, &summarizer_of(config, &compaction), old.as_ref().map(|(text, _)| text.as_str()), &without_notes(&tail[..tail_cut]), upto, cancel).await {
                Ok(text) => summary = Some((text, upto)),
                Err(e) => tracing::warn!(session_id, "history not summarized, trimming instead: {e:#}"),
            }
        }
        let message = summary.as_ref().map(|(text, upto)| (message_of(text, *upto), *upto));
        let summary = message.as_ref().map(|(message, upto)| HistorySummary { message, upto: *upto });
        let head = usize::from(summary.is_some());
        let (mut messages, dropped) = context::request_history(&stored, summary, budget_tokens);
        if dropped > 0 {
            tracing::info!(session_id, dropped, "trimmed history to fit the context window");
        }
        // A provider that binds replayed reasoning to the history gets no shortened payload (context.md section 6.6).
        let cut = if self.model.history_rules(&config.model_ref).append_only { Vec::new() } else { context::shorten::shorten_reporting(&mut messages, head) };
        let origin = Origin::of(&stored, summary.map(|s| s.upto), messages.len(), cut);
        Ok((messages, head, origin))
    }

    /// The history the next request would carry, as far as it is known without a turn (context.md section 2): the summary there
    /// is, the stored messages after it, old payloads shortened; never summarized or trimmed. With how many are the summary.
    /// `model_ref` and `window` are those of the model that would answer this conversation.
    pub(crate) async fn next_history(&self, state: &SessionState, model_ref: &str, window: usize) -> (Vec<Message>, usize, Origin) {
        self.next_history_for(state, model_ref, window, true).await
    }

    /// `next_history`; `reasoning`: the model wants the reasoning of earlier answers back (a side question asks a model that may not).
    pub(crate) async fn next_history_for(&self, state: &SessionState, model_ref: &str, window: usize, reasoning: bool) -> (Vec<Message>, usize, Origin) {
        let (mut stored, old) = history_of(state).await;
        if !reasoning {
            stored.iter_mut().for_each(|m| m.reasoning = None);
        }
        let message = old.as_ref().map(|(text, upto)| (Message::user(summary_message(text, *upto, window)), *upto));
        let summary = message.as_ref().map(|(message, upto)| HistorySummary { message, upto: *upto });
        let head = usize::from(summary.is_some());
        let (mut messages, _) = context::request_history(&stored, summary, usize::MAX);
        let cut = if self.model.history_rules(model_ref).append_only { Vec::new() } else { context::shorten::shorten_reporting(&mut messages, head) };
        let origin = Origin::of(&stored, summary.map(|s| s.upto), messages.len(), cut);
        (messages, head, origin)
    }

    /// Everything before the last user message, summarized into the session's summary
    /// (by hand, or once on a capacity error). `Ok(None)`: there is nothing to summarize.
    pub(crate) async fn compact_rest(&self, (session_id, turn_id): (&str, Option<&str>), state: &SessionState, config: &AgentConfig, cancel: &CancellationToken) -> Result<Option<CompactView>, String> {
        let (stored, old) = history_of(state).await;
        let from = old.as_ref().map_or(0, |(_, upto)| *upto);
        let tail = sanitize_history(&stored[from.min(stored.len())..]);
        let Some(cut) = before_last_user(&tail) else { return Ok(None) };
        let upto = stored_index(&stored, from, &tail, cut);
        let text = self
            .summarize_into((session_id, turn_id), state, &config.model_ref, &summarizer_of(config, &self.compaction_config()), old.as_ref().map(|(text, _)| text.as_str()), &without_notes(&tail[..cut]), upto, cancel)
            .await
            .map_err(|e| format!("{e:#}"))?;
        Ok(Some(CompactView { summary: text, kept_messages: stored.len() - upto }))
    }

    /// A compaction by hand (`POST /api/sessions/:id/compact`, compaction.md section 4):
    /// everything before the last user message. With nothing new before it, the summary
    /// there is, is the answer.
    pub async fn compact(&self, session_id: &str) -> Result<CompactView, CompactError> {
        let state = self.state(session_id).await?;
        let (stored, old) = history_of(&state).await;
        if stored.len() < MIN_MANUAL_MESSAGES {
            return Err(CompactError::TooShort(format!("{} stored messages; compaction needs {}", stored.len(), MIN_MANUAL_MESSAGES)));
        }
        let config = self.config();
        match self.compact_rest((session_id, None), &state, &config, &CancellationToken::new()).await {
            Ok(Some(view)) => Ok(view),
            Ok(None) => match old.filter(|(_, upto)| *upto > 0) {
                Some((text, upto)) => Ok(CompactView { summary: text, kept_messages: stored.len() - upto }),
                None => Err(CompactError::TooShort("nothing before the last message".into())),
            },
            Err(e) => Err(CompactError::Failed(e)),
        }
    }

    /// Ask the summarizer and store its answer as the summary of the first `upto` stored
    /// messages, written before any request uses it.
    async fn summarize_into(&self, (session_id, turn_id): (&str, Option<&str>), state: &SessionState, brain: &str, model_ref: &str, old: Option<&str>, messages: &[Message], upto: usize, cancel: &CancellationToken) -> anyhow::Result<String> {
        if let Some(turn_id) = turn_id {
            self.say_status(session_id, turn_id, format!("summarizing the earlier conversation with {} first", crate::agent::window::name_of(model_ref)));
        }
        // Before the summary replaces the history, the task file holds where the work stands (agent-loop.md E.2).
        self.keep_task(session_id, state, 0, true).await;
        // The images of what is summarized become their descriptions, made now when there is none.
        let mut messages = messages.to_vec();
        self.imageless(session_id, &mut messages, brain, cancel).await;
        // The summary request carries the session's folder (routes.md section 12.5): a compaction by hand runs outside a turn.
        let project = state.meta.lock().await.project.clone();
        let summary = crate::model::CALL_PROJECT.scope(project, summarize_counted(self.model.clone(), model_ref, old, &messages, cancel.clone())).await;
        // Done or failed: the waiting line stops saying so.
        if let Some(turn_id) = turn_id {
            self.say_status(session_id, turn_id, String::new());
        }
        let (text, usage) = summary?;
        // A worker's compaction counts toward its run like its answers do (workflows.md section 14.1).
        self.tap_usage(session_id, crate::workflow::usage::Reported::answer(model_ref, usage.input_tokens, usage.output_tokens, usage.cost));
        {
            let mut meta = state.meta.lock().await;
            let previous = (meta.summary.take(), meta.summary_upto.take());
            (meta.summary, meta.summary_upto) = (Some(text.clone()), Some(upto));
            if let Err(e) = self.store().save_meta(&meta).await {
                (meta.summary, meta.summary_upto) = previous;
                return Err(e.context(format!("summary of session {session_id} not stored")));
            }
        }
        // What was found with `tool_search` may be found again (agent-loop.md D.2); the model gets the task file next (E.3).
        self.clear_found(session_id);
        self.clear_reads(session_id);
        state.task_note_due.store(true, Ordering::Relaxed);
        // The files the work still names, read again (compaction.md section 9).
        if self.compaction_config().restore_files {
            self.restore_files(session_id, state).await;
        }
        // The next prompt is not the one the provider last counted, nor the one the context view shows.
        state.last_input_tokens.store(0, Ordering::Relaxed);
        *state.context.lock().unwrap() = None;
        Ok(text)
    }

    /// Compaction.md section 1, third bullet: compact once and retry the same model
    /// once; only then move to the next model of the walk (`fallbackModel`, or the next entry of a route,
    /// routes.md section 3). With compaction switched off, or nothing to summarize, or a summary that fails: the next at once.
    /// An entry that is left (or ends the turn) in a way that is the provider's, not the request's, cools down.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn on_capacity_error(&self, session_id: &str, turn_id: &str, state: &SessionState, config: &mut AgentConfig, walk: &mut VecDeque<RouteStep>, error: &anyhow::Error, recompacted: bool, cancel: &CancellationToken) -> Step {
        let failed = config.model_ref.clone();
        // A provider rule refused the request (routes.md section 12.6): the turn ends with its sentence. Its words (an address with a
        // port such as 5034) are never read as a busy provider.
        if crate::model::is_rule_refusal(&format!("{error:#}")) {
            return Step::Fail;
        }
        let step = self.capacity_step((session_id, turn_id), state, config, walk, error, recompacted, cancel).await;
        if step != Step::Retry {
            let text = format!("{error:#}");
            let full_window = crate::agent::window::full_window_numbers(&text).is_some();
            let provider_side = !full_window && (is_capacity_error(&text) || is_unreachable_error(&text) || is_relocked_error(&text));
            if let (true, Some(routes)) = (provider_side, self.routes()) {
                let moved_to = (step == Step::Fallback).then_some(config.model_ref.as_str());
                routes.failed(session_id, turn_id, &failed, ErrorClass::of(&text).name(), moved_to);
            }
        }
        step
    }

    #[allow(clippy::too_many_arguments)]
    async fn capacity_step(&self, (session_id, turn_id): (&str, &str), state: &SessionState, config: &mut AgentConfig, walk: &mut VecDeque<RouteStep>, error: &anyhow::Error, recompacted: bool, cancel: &CancellationToken) -> Step {
        let text = format!("{error:#}");
        // A provider that cannot be reached at all: compacting would not help, the fallback is the way out. So it is for a free model
        // that stopped answering (it is locked again, models.md section 15): the same 403 would come back.
        if (is_unreachable_error(&text) && !is_capacity_error(&text)) || is_relocked_error(&text) {
            if !walk.is_empty() {
                self.switch_to_fallback(session_id, config, walk, error);
                return Step::Fallback;
            }
            return Step::Fail;
        }
        if !is_capacity_error(&text) {
            return Step::Fail;
        }
        if !recompacted && self.compaction_config().enabled {
            match self.compact_rest((session_id, Some(turn_id)), state, config, cancel).await {
                Ok(Some(_)) => {
                    tracing::warn!(session_id, "chat model {} could not take the request ({error:#}); the history is compacted and the request retried", config.model_ref);
                    return Step::Retry;
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(session_id, "history not summarized before the retry: {e}"),
            }
        }
        if !walk.is_empty() {
            // A full window is not a failure of the provider (resources.md section 1): its own notice, nobody is left out.
            match crate::agent::window::full_window_numbers(&text) {
                Some((need, window)) => {
                    if self.pass_small_model(session_id, config, walk, window, need).is_err() {
                        return Step::Fail;
                    }
                }
                None => self.switch_to_fallback(session_id, config, walk, error),
            }
            return Step::Fallback;
        }
        Step::Fail
    }

    /// The waiting line says what the wait is (a summary by another model can take long).
    fn say_status(&self, session_id: &str, turn_id: &str, line: String) {
        let _ = self.events.send(AgentEvent::keyed_notice("info", line, format!("turn:{turn_id}:status")).in_session(session_id));
    }

    /// The rest of the turn goes to the next model of the walk: the chat model is overloaded or out of quota (429/503), or its key is broken.
    fn switch_to_fallback(&self, session_id: &str, config: &mut AgentConfig, walk: &mut VecDeque<RouteStep>, error: &anyhow::Error) {
        let Some(next) = walk.pop_front() else { return };
        tracing::warn!(session_id, "chat model {} unavailable ({error:#}); falling back to {}", config.model_ref, next.model_ref);
        let error_text = format!("{error:#}");
        let provider = provider_of(&config.model_ref);
        let key = provider_key(provider, ErrorClass::of(&error_text));
        self.failing.failed(&config.model_ref, key.clone());
        let _ = self.events.send(AgentEvent::keyed_notice("warn", fallback_notice(&config.model_ref, &next.model_ref, &error_text), key).in_session(session_id));
        config.model_ref = next.model_ref;
        config.context_tokens = next.context_tokens;
        config.options.max_output_tokens = next.max_output_tokens;
        // The level of the choice goes only to a model that offers it (picker.md section 4.2).
        self.level_for_fallback(config);
    }
}

/// A free model of OpenCode that was refused (HTTP 403): the text `FREE_LOCKED` of the providers' store starts the failure (models.md section 15).
pub(crate) fn is_relocked_error(text: &str) -> bool {
    text.starts_with("free only inside OpenCode")
}

/// What the owner is told when a turn changes models, and why the first one could not
/// answer (models.md section 5): out of quota when the error says 429 or "quota", a
/// rejected key as before, busy otherwise.
pub(crate) fn fallback_notice(model: &str, fallback: &str, error: &str) -> String {
    if is_relocked_error(error) {
        return format!("{model} is free only inside OpenCode (locked again; Test it in Settings -> Models) - answering with {fallback}");
    }
    format!("{model} {} - answering with {fallback}", ErrorClass::of(error).why())
}

/// The model that summarizes (compaction.md section 3): `fastModel` when it is set, else the chat model.
fn summarizer_of(config: &AgentConfig, compaction: &CompactionConfig) -> String {
    if compaction.fast_model_ref.is_empty() { config.model_ref.clone() } else { compaction.fast_model_ref.clone() }
}

