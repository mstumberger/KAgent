//! The tool-calling loop (port of ZCode `docs/design/v2/loop/tool-calling-loop.md`).
//!
//! Invariants kept from ZCode:
//! - every assistant tool call gets exactly one tool result (synthetic when a call is
//!   denied, cancelled or skipped), so no request ever carries a dangling call;
//! - steering input sent while a turn runs is drained only at a model-request boundary,
//!   never between an assistant tool call and its result;
//! - no hard tool-call cap: the loop ends on a plain answer, cancellation or a
//!   configurable iteration safety valve (small local models sometimes loop).

use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::model::{ModelClient, ModelDelta, ModelOptions, ModelRequest};
use crate::permission::{PermissionBroker, PermissionEngine};
use crate::protocol::{AgentEvent, Message, ToolCall, Usage, Via};
use crate::session::SessionStore;
use crate::tool::ToolRegistry;
pub mod cache;
mod calls;
pub mod outside;
pub mod children;
mod attended;
pub mod conduct;
pub mod daemon_words;
mod config;
pub mod context_view;
pub mod declare;
mod folders;
mod listed;
pub mod hooks;
pub mod last_turn;
mod limit;
pub use limit::{is_limit_account, short_ending};
mod paused;
#[cfg(test)]
mod tests_last_turn;
#[cfg(test)]
mod tests_voice_work;
pub mod title;
pub(crate) mod state;
pub mod notes;
pub mod notice;
mod outcome_guard;
mod picker;
pub mod project;
pub mod recalled;
pub mod restore;
pub mod project_rules;
pub(crate) mod rule_doors;
pub use rule_doors::MAX_PARENTS;
mod recording;
pub mod results;
mod root_calls;
pub mod routes;
mod spawn;
pub mod spend;
mod tap;
pub mod task_file;
mod turn;
mod unasked;
pub mod vision;

pub use crate::context::sanitize_history;
use crate::compact::Step;
use crate::context::history_budget_tokens;
use state::{SessionState, Taken, TurnInput};
pub use config::{AgentConfig, AgentDeps, CompactionSource, ConfigSource, RuleSink, SendOutcome, TurnContext, TurnOpts};
pub use hooks::{AgentHooks, HookEvent, HookInput, HookVerdict, ToolHooks};
pub use tap::{call_hash, CallTap, Permit, RequestGate, StreamTap, Streamed, UsageTap};
pub use turn::{TurnHandle, TurnResult};
pub use crate::compact::is_capacity_error;
pub const DEFAULT_TITLE: &str = "New session";
/// Whether a gated tool group is on now (`Agent::set_group_gate`).
pub type GroupGate = Arc<dyn Fn() -> bool + Send + Sync>;
/// The sessions in memory, by id; shared with the background title task (`title.rs`).
pub(crate) type Sessions = Arc<Mutex<std::collections::HashMap<String, Arc<SessionState>>>>;

/// Error of a turn whose loop panicked; the panic itself goes to the log.
const INTERNAL_ERROR: &str = "internal error (see log)";
/// How a turn ends when the model answered with neither text nor a tool call twice
/// (Ollama drops a call it cannot parse): failed, so the owner sees it.
pub const NO_ANSWER: &str = "the model gave no answer (asked twice): try again, or choose another chat model";

pub struct Agent {
    pub(crate) audit: Option<Arc<crate::audit::AuditLog>>,
    pub(crate) model: Arc<dyn ModelClient>,
    tools: Arc<ToolRegistry>,
    permissions: Arc<PermissionEngine>,
    broker: Arc<PermissionBroker>,
    store: SessionStore,
    pub(crate) events: broadcast::Sender<AgentEvent>,
    config: ConfigSource,
    on_rules_changed: Option<RuleSink>,
    sessions: Sessions,
    /// Session titles refined in the background (see `title.rs`).
    refined: title::Refined,
    tool_groups: Mutex<Option<Vec<String>>>,
    /// Groups behind a switch (`set_group_gate`).
    group_gates: Mutex<Vec<(&'static str, GroupGate)>>,
    services: Option<Arc<crate::tool::ToolServices>>,
    compaction: Mutex<Option<CompactionSource>>,
    /// The subagents of this run and what a restricted session may do (`children.rs`).
    pub(crate) children: children::Children,
    /// The daemon's hooks of the loop, and the context they added (`hooks.rs`).
    pub(crate) hooks: hooks::HookState,
    /// Providers that failed and have not answered since (`notice.rs`).
    pub(crate) failing: notice::Failing,
    /// Notes of the daemon into running turns (`notes.rs`).
    pub(crate) notes: notes::Notes,
    /// `tools.declare` and the tools found with `tool_search`, by session (`declare.rs`).
    declare: Mutex<Option<declare::DeclareSource>>,
    found: Mutex<std::collections::HashMap<String, Vec<String>>>,
    /// What keeps the start of a conversation's requests the same for a provider's prompt cache (`cache.rs`).
    pub(crate) cache: cache::CacheState,
    /// Where the conversations that switched on "Record for tests" are written (`recording.rs`).
    recorder: Mutex<Option<Arc<crate::recording::Recorder>>>,
    /// Who reads images for a Brain (`vision.rs`).
    vision: Mutex<Option<vision::VisionSource>>,
    /// The text of images read on this machine, when the daemon has OCR (`vision.rs`).
    local_reader: Mutex<Option<Arc<dyn vision::LocalReader>>>,
    /// What was read locally, by `<session>:<image>`: `None` is "could not be read".
    local_read: Mutex<std::collections::HashMap<String, Option<vision::LocalText>>>,
    /// The daemon's routes (`routes.rs`).
    routes: Mutex<Option<Arc<dyn routes::Routes>>>,
    /// The provider rules per project (routes.md section 12), from the daemon. Unset: no rule anywhere.
    project_rules: Mutex<Option<Arc<dyn project_rules::ProjectRules>>>,
    /// Descriptions made for an image that was not stored with one, by `<session>:<image>`.
    described: Mutex<std::collections::HashMap<String, String>>,
    /// The outside agents whose calls run now (`outside.rs`).
    callers: outside::Callers,
    /// The workflow engine's ear on the answers of every session (`tap.rs`).
    pub(crate) tap: tap::TapSlot,
    /// The project checks a workflow run of this agent is running: its Stop all cancels them (workflows.md section 16.4).
    pub(crate) checks: Arc<crate::workflow::checks::run::LiveChecks>,
    /// The spend guard: its source, the notes given and a switch card's answer (`spend.rs`).
    pub(crate) spend: spend::SpendState,
    /// Big results saved to files, the reads that answer "unchanged" and the repeat note (`results.rs`).
    pub(crate) results: results::ResultsState,
    /// The memories recalled for a turn and their project rule, from the daemon (`recalled.rs`).
    recall: Mutex<Option<Arc<dyn recalled::Recall>>>,
    /// The owner's memory a child starts with, under the project rule (memory.md section 12.7), from the daemon. Unset: no memory in a brief.
    child_memory: Mutex<Option<Arc<dyn children::ChildMemory>>>,
    /// The folder of each loaded session, read without waiting (`folders.rs`).
    pub(crate) folders: folders::Folders,
    /// Calls whose card only a click answers (`root_calls.rs`, network-guard.md section 13.5).
    click_only: Mutex<std::collections::HashSet<String>>,
    /// Words after silent rounds and no fourth identical call, per turn (`conduct.rs`, agent-loop.md section I).
    pub(crate) conduct: conduct::ConductState,
}

impl Agent {
    pub fn new(deps: AgentDeps) -> Arc<Self> {
        Arc::new(Self {
            audit: deps.audit,
            model: deps.model,
            tools: deps.tools,
            permissions: deps.permissions,
            broker: deps.broker,
            store: deps.store,
            events: deps.events,
            config: deps.config,
            on_rules_changed: deps.on_rules_changed,
            sessions: Arc::new(Mutex::new(std::collections::HashMap::new())),
            refined: Default::default(),
            tool_groups: Mutex::new(None),
            group_gates: Mutex::new(Vec::new()),
            services: deps.services,
            compaction: Mutex::new(None),
            children: Default::default(),
            hooks: hooks::HookState::new(deps.hooks),
            failing: Default::default(),
            notes: Default::default(),
            declare: Mutex::new(None),
            found: Mutex::new(std::collections::HashMap::new()),
            cache: Default::default(),
            recorder: Mutex::new(None),
            vision: Mutex::new(None),
            local_reader: Mutex::new(None),
            local_read: Mutex::new(std::collections::HashMap::new()),
            routes: Mutex::new(None),
            project_rules: Mutex::new(None),
            described: Mutex::new(std::collections::HashMap::new()),
            callers: Default::default(),
            tap: Default::default(),
            checks: Default::default(),
            spend: Default::default(),
            results: Default::default(),
            recall: Mutex::new(None),
            child_memory: Mutex::new(None),
            click_only: Mutex::new(std::collections::HashSet::new()),
            folders: Default::default(),
            conduct: Default::default(),
        })
    }

    /// Where `settings.compaction` and the fast model are read before each request. Unset: the defaults, no fast model.
    pub fn set_compaction_source(&self, source: CompactionSource) {
        *self.compaction.lock().unwrap() = Some(source);
    }

    pub(crate) fn compaction_config(&self) -> crate::compact::CompactionConfig {
        let source = self.compaction.lock().unwrap().clone();
        source.map_or_else(Default::default, |read| read())
    }

    /// `compaction_config` for a request to `model_ref`: a model with a price has the paid line (compaction.md section 1).
    pub(crate) fn compaction_for(&self, model_ref: &str) -> crate::compact::CompactionConfig {
        let paid = self.spend_source().is_some_and(|s| s.paid(model_ref));
        self.compaction_config().for_model(paid)
    }

    pub fn tools(&self) -> &Arc<ToolRegistry> {
        &self.tools
    }
    pub fn store(&self) -> &SessionStore {
        &self.store
    }
    pub fn broker(&self) -> &Arc<PermissionBroker> {
        &self.broker
    }
    pub fn permissions(&self) -> &Arc<PermissionEngine> {
        &self.permissions
    }
    pub fn audit(&self) -> Option<&Arc<crate::audit::AuditLog>> {
        self.audit.as_ref()
    }
    pub fn services(&self) -> Option<&Arc<crate::tool::ToolServices>> {
        self.services.as_ref()
    }

    /// The configuration for no turn in particular (live voice, compaction): the source
    /// is asked with an empty context, so it sees no user message.
    pub fn config(&self) -> AgentConfig {
        (self.config)(TurnContext::default())
    }

    /// Start a turn, or queue the input as steering when one is running.
    pub fn send(
        self: &Arc<Self>,
        session_id: &str,
        input: String,
        via: Via,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<SendOutcome>> + Send + '_>> {
        self.send_with(session_id, input, via, TurnOpts::default())
    }

    /// `send` with options of this one turn (`TurnOpts`).
    pub fn send_with(
        self: &Arc<Self>,
        session_id: &str,
        input: String,
        via: Via,
        opts: TurnOpts,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<SendOutcome>> + Send + '_>> {
        let this = self.clone();
        let sid = session_id.to_string();
        let plan = opts.plan;
        let input = TurnInput { text: input, via, system_suffix: opts.system_suffix, images: opts.images, resume: false, after_limit: false };
        Box::pin(async move {
            // Before the turn starts (plan-todo.md section 2), so its first call is restricted too.
            if plan {
                this.set_planning(&sid, true).await?;
            }
            this.start(&sid, input).await
        })
    }

    pub(super) async fn start(self: Arc<Self>, session_id: &str, input: TurnInput) -> anyhow::Result<SendOutcome> {
        let state = self.state(session_id).await?;
        // The owner spoke or wrote: a message typed earlier may now be sent (tools/message.rs).
        if matches!(input.via, Via::Text | Via::Voice | Via::Telegram) {
            crate::tools::message::owner_turn(session_id);
        }
        // Images nobody can read refuse the turn before it starts (vision.md section 2).
        self.check_images(session_id, &state, &input.images).await?;
        match state.take(&input) {
            Taken::Turn(cancel) => {
                let turn_id = uuid::Uuid::new_v4().to_string();
                let handle = self.spawn_turn(session_id, turn_id.clone(), input, state, cancel);
                Ok(SendOutcome::Started { turn_id, handle })
            }
            Taken::Queued if input.resume => {
                // A retry never queues: it would append the owner's message again.
                state.pending.lock().unwrap().pop_back();
                Err(last_turn::RetryRefused::Running.into())
            }
            Taken::Queued => {
                // The running turn is told what the new message means (agent-loop.md C.2): it replaces the task.
                if matches!(input.via, Via::Text | Via::Voice | Via::Telegram) {
                    self.notes.push(session_id, notes::NoteKind::Owner, "", notes::owner_message(&input.text));
                }
                Ok(SendOutcome::Queued)
            }
        }
    }

    /// A note for every session whose turn is running: the owner changed a setting (agent-loop.md C.2).
    pub fn note_running(&self, kind: notes::NoteKind, key: &str, text: &str) {
        let running: Vec<String> = self.sessions.lock().unwrap().iter().filter(|(_, s)| s.running.lock().unwrap().is_some()).map(|(id, _)| id.clone()).collect();
        for id in running {
            self.notes.push(&id, kind, key, text.to_string());
        }
    }

    /// Before a model request: what changed on disk, the model, the todo list; then the notes as one stored message.
    async fn push_notes(&self, session_id: &str, state: &SessionState, model_ref: &str, turn_start: bool) -> anyhow::Result<()> {
        self.clock_check(session_id, chrono::Local::now(), turn_start);
        // A subagent's model request ends its silence (agents.md section 2a); its model is the one its end reports the budget of.
        self.children.active(session_id, chrono::Utc::now(), model_ref);
        for path in crate::tools::seen::changed(session_id) {
            self.notes.push(session_id, notes::NoteKind::File, &path, notes::file_changed(&path));
        }
        self.notes.brain_check(session_id, model_ref);
        // The task file, after a compaction and at the start of a continued turn (agent-loop.md E.3), unless the request still
        // carries a copy of it (context.md section 4.5).
        if state.task_note_due.swap(false, std::sync::atomic::Ordering::Relaxed) && !self.task_note_visible(state).await {
            if let Some(note) = self.task_note(state).await {
                self.notes.push(session_id, notes::NoteKind::Task, "", note);
            }
        }
        let open: Vec<String> = state.meta.lock().await.todo.iter().filter(|t| t.status != crate::todo::TodoStatus::Completed).map(|t| t.content.clone()).collect();
        self.notes.todo_check(session_id, &open);
        // The owner's messages to a worker come first, as their own message (steering.md section 3).
        let steer = self.notes.drain_steer(session_id);
        let mut out: Vec<Message> = Vec::new();
        if !steer.is_empty() {
            out.push(notes::steer_message(&steer.iter().map(|(_, text)| text.clone()).collect::<Vec<_>>()));
            self.steer_delivered(session_id, &steer.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>());
        }
        out.extend(self.notes.drain(session_id));
        self.push_messages(session_id, state, out).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn turn_loop(
        &self,
        session_id: &str,
        turn_id: &str,
        input: TurnInput,
        state: &SessionState,
        cancel: &CancellationToken,
        usage: &mut Usage,
        text: Arc<Mutex<String>>,
    ) -> anyhow::Result<()> {
        // Before the message is stored: for the prompt, this turn's message is the latest user message.
        let turn = self.turn_context(session_id, state, &input.text).await;
        let mut config = (self.config)(turn);
        // A subagent's turn: the model, the iteration limit and the block of its job.
        self.apply_job(session_id, &mut config);
        // A conversation's own model and effort (picker.md section 4.2).
        self.apply_choice(session_id, state, &mut config).await;
        // The folder attached to the conversation, and its AGENTS.md (sidebar.md section 4.3).
        // The session's part of the system text (context.md section 6.2): block 2, after the static prompt.
        config.session_prompt.push_str(&self.project_block(state).await);
        if let Some(block) = &input.system_suffix {
            config.session_prompt.push_str(block);
        }
        let (mut recompacted, mut asked_again) = (false, false);
        if config.model_ref.trim().is_empty() {
            anyhow::bail!("no chat model selected - pick one in Settings -> Providers");
        }
        // The models this turn may walk over (routes.md section 3): the first is the model of the first request.
        let mut walk = self.start_walk(session_id, turn_id, &mut config)?;
        // Hooks (hooks.md section 4): `SessionStart` before the first turn of a session, then
        // `UserPromptSubmit`. What they add, and what a `PostToolUse` hook adds, is a stored
        // user message in the next model request: at most `hook_budget` characters a turn.
        self.turn_hooks(session_id, state, &input.text, input.via).await;
        let mut hook_budget = hooks::CONTEXT_CHARS_PER_TURN;
        // Work the owner stopped (agent-loop.md H.2a): who sent the turn, then the owner's words, decide what it does with it.
        let mut pause = paused::TurnPause::begin(state, &input);
        // "Continue" after the request limit: the go-on note, stored by this turn at its first request (context.md section 5).
        let mut go_on = input.after_limit.then(limit::continue_note);
        // A new turn of the owner with a task file: the file first, then his message, read last (agent-loop.md I.2).
        self.mark_place(session_id, input.via);
        let task_given = !input.resume && self.task_note_before(session_id, state, &input.text, input.via).await?;
        // A retry goes on from the stored history: the owner's message is already there.
        if !input.resume {
            let images = self.describe_for_brain(session_id, &config.model_ref, input.images, cancel).await?;
            if let Some(recorder) = self.recording_on(state).await {
                recorder.turn(session_id, &input.text, input.via);
            }
            self.push_messages(session_id, state, vec![Message::user(input.text).with_via(input.via).with_images(images)]).await?;
        }
        // The memories recalled for this message, as a stored note after it (memory.md section 2): not in the system text.
        self.recall_note(session_id, state).await?;
        let mut iteration = 0usize;
        // A turn that went on from a task file (a restart, a cancel, open items) is given the file at its first request.
        if state.meta.lock().await.task.is_some() && !task_given {
            state.task_note_due.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let mut turn_calls = 0usize;
        // The request after the limit has no tools and writes the answer (context.md section 5); its note is stored once.
        let mut wrapping = false;
        // The end at the request limit (context.md section 5): what ran, the limit's own retry, the requests-left note.
        let mut wrap = limit::Wrap::new(config.max_iterations);
        // The spend guard (spend.md): who the turn spends for, and what this turn's answers to its card cover.
        let spend_ctx = self.spend_context(session_id, input.via).await;
        let mut turn_spend = spend::TurnSpend::default();
        loop {
            if cancel.is_cancelled() {
                return Ok(());
            }
            // Model-request boundary: drain steering input queued while we worked.
            let mut late = String::new();
            let queued: Vec<TurnInput> = state.pending.lock().unwrap().drain(..).collect();
            let mut steering: Vec<Message> = Vec::new();
            for queued in queued {
                pause.queued(state, &queued);
                // A queued message that names a skill adds its block from this request on.
                late.push_str(queued.system_suffix.as_deref().unwrap_or_default());
                let images = self.describe_for_brain(session_id, &config.model_ref, queued.images, cancel).await?;
                steering.push(Message::user(queued.text).with_via(queued.via).with_images(images));
            }
            self.push_messages(session_id, state, steering).await?;
            config.session_prompt.push_str(&late);
            self.push_messages(session_id, state, self.hook_messages(session_id, &mut hook_budget)).await?;
            self.keep_task(session_id, state, turn_calls, false).await;
            self.push_notes(session_id, state, &config.model_ref, iteration == 0).await?;

            iteration += 1;
            let limit = config.max_iterations.max(1);
            // A turn the spend guard wraps (spend.md section 3.3) makes its last request now; the guard stored its note.
            let last = iteration > limit || turn_spend.ending.is_some();
            if iteration > limit + 1 {
                return Err(limit::error(config.max_iterations));
            }
            if last && !wrapping {
                wrapping = true;
                if turn_spend.ending.is_none() {
                    self.push_messages(session_id, state, vec![limit::note(limit)]).await?;
                }
            }
            let notes: Vec<Message> = go_on.take().into_iter().chain(pause.note_due(iteration)).chain(wrap.left_due(iteration, limit, last)).collect();
            self.push_messages(session_id, state, notes).await?;
            // A budget of a workflow run (workflows.md section 17.3): asked before the request is built, outside the model. A refusal ends the
            // turn and the provider is never called; the permit stays until the answer is counted.
            let permit = self.request_permit(session_id).map_err(anyhow::Error::msg)?;

            // The tools of this session: a subagent is offered only those of its profile.
            // The latest user message decides which groups win when not all fit, and which are declared in `core` mode.
            let hint = declare::hint_of(&state.messages.lock().await);
            let n_declared = self.declared(session_id, self.tools_for(session_id), &hint).len();
            let answer_schema = self.restriction(session_id).and_then(|r| r.answer_schema);
            let tools = if answer_schema.is_some() || last || pause.words_only() { Vec::new() } else { self.request_tools(session_id, &hint, config.context_tokens) };
            // A declared tool stays declared until the next compaction (agent-loop.md D.1): kept now, not for the empty set of the last request.
            if !tools.is_empty() {
                self.keep_declared(session_id, &tools, config.context_tokens);
            }
            if tools.len() < n_declared && iteration == 1 {
                tracing::info!(session_id, kept = tools.len(), of = n_declared, "small context window: advertising a reduced tool set");
            }
            let tools_chars: usize = tools.iter().map(|t| t.description.len() + t.input_schema.to_string().len()).sum();
            // Plan mode (plan-todo.md section 2), read before every request: the session
            // enters and leaves it while a turn runs. Both blocks are built here and never
            // kept in `config`, so a compaction or a fallback cannot lose them.
            let (planning, approved_plan) = self.current_plan(state).await;
            let mut system = config.system_prompt.clone();
            let system_static = system.len();
            system.push_str(&config.session_prompt);
            if planning {
                system.push_str(crate::plan::PLAN_PROMPT);
            }
            if let Some(plan) = approved_plan.as_ref() {
                system.push_str(&crate::plan::approved_prompt(&plan.text));
            }
            let budget = history_budget_tokens(
                config.context_tokens,
                config.options.max_output_tokens.unwrap_or(4_096) as usize,
                system.len(),
                tools_chars,
            );
            // Summarized or trimmed first (compaction.md sections 1 and 4), old payloads shortened (context.md section 4.3).
            let (mut messages, head) = self.request_history(session_id, state, &config, budget, cancel).await?;
            // A note of recalled memories goes only with what this turn's project rule allows (memory.md section 12.3).
            self.recall_rule(session_id, &mut messages);
            // The images of the last 6 messages as pixels, the rest as their descriptions (vision.md section 2).
            self.images_for_request(session_id, &mut messages, &config.model_ref, cancel).await;
            // "Record for tests" (agent-loop.md G.2): what the model is shown, kept for the step.
            let recording = self.recording_on(state).await.map(|recorder| (recorder, tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), messages.clone()));
            config.model_ref.clone_into(&mut state.asked.lock().unwrap());
            // Where the previous request ended, for the cache markers of a provider (context.md section 6.2).
            let previous_end = self.previous_end(session_id, &messages);
            let request = ModelRequest {
                model_ref: config.model_ref.clone(),
                system,
                messages,
                tools,
                options: ModelOptions { response_schema: answer_schema, ..config.options.clone() },
                layout: crate::model::RequestLayout { system_static, previous_end },
            };
            // What the request carries, for the context view (context.md section 2): counted now, completed by the answer.
            let view = self.context_of(session_id, &request, head, config.context_tokens);
            // The spend guard, enforced here before anything is sent (spend.md section 3): the estimate is the daemon's own count.
            let built = spend::card::Built { session_id, state, config: &config, tokens: view.used, last, cancel };
            match self.spend_gate(built, spend_ctx.as_ref(), &mut turn_spend).await {
                spend::Gate::Send => {}
                spend::Gate::Again => {
                    iteration -= 1;
                    continue;
                }
                spend::Gate::End(said) => {
                    self.spend_end(session_id, turn_id, state, input.via, &said, &text).await;
                    return Err(anyhow::anyhow!(said));
                }
            }
            let (tx, mut rx) = mpsc::unbounded_channel::<ModelDelta>();
            let events = self.events.clone();
            let (sid, tid) = (session_id.to_string(), turn_id.to_string());
            // Deltas go to the UI and, the text ones, to the turn's result.
            let streamed = text.clone();
            let forward = tokio::spawn(async move {
                while let Some(d) = rx.recv().await {
                    let ev = match d {
                        ModelDelta::Text(chunk) => {
                            streamed.lock().unwrap().push_str(&chunk);
                            AgentEvent::TextDelta { session_id: sid.clone(), turn_id: tid.clone(), text: chunk }
                        }
                        ModelDelta::Reasoning(chunk) => {
                            AgentEvent::ReasoningDelta { session_id: sid.clone(), turn_id: tid.clone(), text: chunk }
                        }
                        ModelDelta::Status(line) => match AgentEvent::keyed_notice("info", line, format!("turn:{tid}:status")) {
                            AgentEvent::Notice { level, text, key, kind, action, actions, ms, .. } => AgentEvent::Notice { level, text, key, session_id: Some(sid.clone()), kind, action, actions, ms },
                            other => other,
                        },
                    };
                    let _ = events.send(ev);
                }
            });
            let limit = self.restriction(session_id).is_some_and(|r| r.worker).then_some(children::WORKER_REQUEST_LIMIT);
            // The folder now, not at the turn's start: a conversation the owner moved is under its new project's rule from this
            // request on (routes.md section 12.3).
            let project = state.meta.lock().await.project.clone();
            let response = crate::model::CALL_PROJECT
                .scope(project, async {
                    match limit {
                        Some(limit) => tokio::time::timeout(limit, self.model.complete(request, tx, cancel.clone())).await.unwrap_or_else(|_| Err(anyhow::anyhow!("{}{} s (a worker's request is limited)", children::REQUEST_TIMEOUT_PREFIX, limit.as_secs()))),
                        None => self.model.complete(request, tx, cancel.clone()).await,
                    }
                })
                .await;
            let _ = forward.await;
            // A full or overloaded model (compaction.md section 1): compacted once and retried, then the fallback.
            if let Err(e) = &response {
                match self.on_capacity_error(session_id, turn_id, state, &mut config, &mut walk, e, recompacted, cancel).await {
                    Step::Retry => {
                        recompacted = true;
                        iteration -= 1;
                        continue;
                    }
                    Step::Fallback => {
                        iteration -= 1;
                        continue;
                    }
                    Step::Fail => {}
                }
            }
            let response = response?;
            // A provider that failed answers again: its error toast closes (notices.md section 1).
            if let Some(recovery) = self.failing.answered(&config.model_ref) {
                let _ = self.events.send(recovery.in_session(session_id));
            }
            if let Some(routes) = self.routes() {
                routes.answered(session_id, turn_id, &config.model_ref);
            }
            usage.input_tokens += response.usage.input_tokens;
            usage.output_tokens += response.usage.output_tokens;
            usage.cache_read_tokens += response.usage.cache_read_tokens;
            usage.cache_write_tokens += response.usage.cache_write_tokens;
            usage.reasoning_tokens += response.usage.reasoning_tokens;
            let charge = self.spend_answered(spend_ctx.as_ref(), &config.model_ref, &response.usage);
            self.context_answered(state, view, &response.usage, charge).await;
            // The workflow engine counts a worker's answers against its run and task (workflows.md section 14).
            self.tap_usage(session_id, crate::workflow::usage::Reported::answer(&config.model_ref, response.usage.input_tokens, response.usage.output_tokens, response.usage.cost));
            drop(permit);
            // The provider's count of the prompt calibrates the estimate (compaction.md section 6).
            state.last_input_tokens.store(response.usage.input_tokens, std::sync::atomic::Ordering::Relaxed);

            // The last request offered no tools: a call in its answer is not run (context.md section 5).
            let dropped = last && !response.tool_calls.is_empty();
            let offered = if last { Vec::new() } else { response.tool_calls };
            let calls: Vec<ToolCall> = offered
                .into_iter()
                .enumerate()
                .map(|(i, mut c)| {
                    if c.id.is_empty() {
                        c.id = format!("call_{}_{i}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                    }
                    c
                })
                .collect();
            // Neither text nor a call: asked once more, then the turn fails with NO_ANSWER.
            if calls.is_empty() && response.text.trim().is_empty() && !cancel.is_cancelled() {
                tracing::warn!(session_id, turn_id, retry = !(asked_again || last && wrap.retried()), "the model gave no answer");
                if last && turn_spend.ending.is_none() {
                    self.limit_empty((session_id, turn_id), state, input.via, &mut wrap, dropped, &text).await?;
                    iteration -= 1;
                    continue;
                }
                anyhow::ensure!(!asked_again, NO_ANSWER);
                asked_again = true;
                iteration -= 1;
                continue;
            }
            if let Some((recorder, declared, shown)) = recording.as_ref() {
                recorder.step(session_id, declared.clone(), shown.clone(), crate::recording::RecResponse { text: response.text.clone(), tool_calls: calls.clone() });
            }
            let spoke = !response.text.trim().is_empty();
            let mut assistant = Message::assistant(response.text, calls.clone()).with_via(input.via);
            assistant.provider_state = response.provider_state;
            if last && turn_spend.ending.is_none() && !cancel.is_cancelled() {
                return Err(self.limit_answer((session_id, turn_id), state, input.via, assistant, &wrap, &text).await);
            }
            self.push_messages(session_id, state, vec![assistant]).await?;
            // Words after silent rounds (agent-loop.md I.1): the `quiet` note goes with the next request.
            self.conduct_round(session_id, turn_id, spoke, !calls.is_empty());

            if calls.is_empty() {
                if last {
                    return Err(turn_spend.ending.take().map(anyhow::Error::msg).unwrap_or_else(|| limit::error(config.max_iterations)));
                }
                if state.pending.lock().unwrap().is_empty() || cancel.is_cancelled() {
                    return Ok(());
                }
                continue;
            }
            let done = self.execute_asked_calls(session_id, turn_id, state, &calls, cancel, config.privilege, crate::permission::Origin::of_via(input.via)).await;
            let (results, statuses): (Vec<Message>, Vec<crate::protocol::ToolCallStatus>) = done.into_iter().unzip();
            if let Some((recorder, _, _)) = recording.as_ref() {
                self.record_results(recorder, session_id, &calls, &results);
            }
            wrap.tally.add(&results, &statuses);
            self.push_messages(session_id, state, results).await?;
            turn_calls += calls.len();
            self.notes.count_calls(session_id, &calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>());
            self.found_by_call(session_id, &calls);
        }
    }
}
