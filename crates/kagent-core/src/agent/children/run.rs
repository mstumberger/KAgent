//! The orchestration (agents.md sections 2 and 3), as methods of `Agent`: start a child
//! (its session, its restriction, its job) under the concurrency limit, follow its turn,
//! start the next in the queue, tell the parent how it ended, and the shared path of a
//! background task's completion (`notify`). Tested with the scripted model in
//! `tests/subagents.rs`.

mod answer;
mod start;

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use super::super::{notes, Agent, AgentConfig, SendOutcome, TurnHandle, TurnResult};
use super::registry::{Child, Job};
use super::*;
use crate::audit::remote::scope;
use crate::protocol::{AgentEvent, Message, Role, TurnStatus, Via};
use crate::session::SessionOrigin;
use crate::tool::{CallAssessment, ToolSpec};

/// How long deleting a session still waits for its cancelled turn, so its files go after it.
const END_GRACE: Duration = Duration::from_secs(2);
impl Agent {
    /// At most `max` subagents run at once (`subagents.maxConcurrent`); the rest wait.
    pub async fn set_max_concurrent_children(self: &Arc<Self>, max: usize) {
        self.children.set_max(max.max(1));
        self.pump_children().await;
    }

    /// Where the window of a profile's model is read (`None`: the chat model's is kept).
    pub fn set_model_window(&self, source: ModelWindow) {
        self.children.set_model_window(source);
    }

    /// Restrict the tools of `session_id` to `groups` (agents.md section 2): a call outside
    /// them is refused when it runs. `None` or empty: every enabled group.
    pub fn set_session_tool_groups(&self, session_id: &str, groups: Option<Vec<String>>) {
        let mut restriction = self.restriction(session_id).unwrap_or_default();
        restriction.groups = groups.filter(|groups| !groups.is_empty());
        self.children.restrict(session_id, restriction);
    }

    /// Refuse in `session_id` every call whose assessment is not read-only (`explore`).
    pub fn set_session_read_only(&self, session_id: &str, read_only: bool) {
        let mut restriction = self.restriction(session_id).unwrap_or_default();
        restriction.read_only = read_only;
        self.children.restrict(session_id, restriction);
    }

    pub(crate) fn restriction(&self, session_id: &str) -> Option<Restriction> {
        self.children.restriction(session_id)
    }

    /// The tools a session is offered: the enabled groups, less what its restriction takes.
    pub(crate) fn tools_for(&self, session_id: &str) -> Vec<ToolSpec> {
        let restriction = self.restriction(session_id);
        // What the owner left out of the conversation (context.md section 10): not declared, and refused when called.
        let off = self.left_out(session_id);
        self.tools
            .specs()
            .into_iter()
            .filter(|t| !off.hides_tool(&t.name) && self.tool_enabled(&t.name) && self.offered_here(session_id, &t.name) && restriction.as_ref().map_or(!WORKER_ONLY.contains(&t.name.as_str()), |r| r.allows(&t.name)))
            .map(|t| self.offer(session_id, t)).collect()
    }

    pub(crate) fn tool_names_for(&self, session_id: &str) -> String {
        self.tools_for(session_id).iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    /// The assessment of a call of a subagent: its summary is prefixed with the name of
    /// its job, so its approval card says whose call it is (agents.md section 2). A call
    /// of any other session is returned as it is.
    pub(crate) fn named(&self, session_id: &str, mut assessment: CallAssessment) -> CallAssessment {
        if let Some((_, view, _, _)) = self.children.get(session_id) {
            assessment.summary = format!("subagent \"{}\": {}", view.title, assessment.summary);
        }
        assessment
    }

    /// The session is a subagent's (or a workflow worker's).
    pub(crate) fn is_child(&self, session_id: &str) -> bool {
        self.children.get(session_id).is_some()
    }

    /// The refusal of a restricted session, when there is one (read after `tool_enabled`).
    pub(crate) fn child_refusal(&self, session_id: &str, tool: &str, call: &CallAssessment) -> Option<String> {
        self.children.refusal(session_id, tool, call)
    }

    /// The model of a subagent's job, when it names one.
    pub(crate) fn job_model(&self, session_id: &str) -> Option<String> {
        self.children.job(session_id).map(|job| job.model_ref).filter(|m| !m.trim().is_empty())
    }

    /// A subagent's turn runs with the model and the iteration limit of its job, and its
    /// system prompt ends with the subagent block.
    pub(crate) fn apply_job(&self, session_id: &str, config: &mut AgentConfig) {
        let Some(job) = self.children.job(session_id) else { return };
        if !job.model_ref.trim().is_empty() {
            config.model_ref = job.model_ref;
            if let Some(info) = self.children.model_window().and_then(|read| read(&config.model_ref)) {
                config.context_tokens = info.context_tokens;
                if info.max_output_tokens.is_some() {
                    config.options.max_output_tokens = info.max_output_tokens;
                }
            }
        }
        // A worker of a run cannot run on for minutes: its answer is capped (a small model once wrote 15000 tokens of calls).
        if let Some(r) = self.restriction(session_id).filter(|r| r.worker) {
            let cap = if r.read_only { WORKER_READ_ONLY_MAX_OUTPUT } else { WORKER_MAX_OUTPUT };
            config.options.max_output_tokens = Some(config.options.max_output_tokens.map_or(cap, |n| n.min(cap)));
        }
        // The retry for the answer's shape is one request (agents.md section 12.4).
        config.max_iterations = if self.children.is_retrying(session_id) { 1 } else { job.max_iterations.max(1) };
        config.session_prompt.push("job", &job.block);
    }

    /// Where the owner's memory for a child's brief is built (memory.md section 12.7), from the daemon. Unset: no memory in a brief.
    pub fn set_child_memory(&self, source: Arc<dyn ChildMemory>) {
        *self.child_memory.lock().unwrap() = Some(source);
    }

    pub(crate) fn child_memory(&self) -> Option<Arc<dyn ChildMemory>> {
        self.child_memory.lock().unwrap().clone()
    }

    /// Hold the next answers of child `id` to a JSON schema, with no tools (the planner's repair pass); `None` frees it.
    pub fn constrain_child(&self, id: &str, schema: Option<serde_json::Value>) -> bool {
        self.children.set_answer_schema(id, schema)
    }

    /// Send an event to the windows (the engine of workflows uses it).
    pub fn emit(&self, event: AgentEvent) {
        let _ = self.events.send(event);
    }

    pub(crate) fn child_event(&self, parent: &str, view: &ChildView) {
        let _ = self.events.send(AgentEvent::SubagentUpdated { session_id: parent.into(), child: view.clone(), status: view.status });
    }

    /// Start the turn of a child that has a slot. One that cannot start ends as failed
    /// here; the queue goes on where the caller loops (`pump_children`). It starts for the device that is behind it, whoever freed the slot.
    pub(super) async fn launch_child(self: &Arc<Self>, id: &str) {
        scope(self.children.behind(id), self.launch(id)).await;
    }

    async fn launch(self: &Arc<Self>, id: &str) {
        if self.children.is_coder(id) {
            return self.launch_coder(id).await;
        }
        let Some(text) = self.children.take_text(id) else { return };
        // Said running before the turn exists, so the end of a turn that fails at once
        // (no chat model) can never reach the UI before the state it ends.
        if let Some(view) = self.children.started(id) {
            if let Some((parent, _, _, _)) = self.children.get(id) {
                self.child_event(&parent, &view);
            }
        }
        match self.send(id, text, Via::Agent).await {
            Ok(SendOutcome::Started { handle, .. }) => self.watch_child(id.to_string(), handle),
            // Never queued: a new child's session has no turn.
            Ok(SendOutcome::Queued) => {}
            Err(e) => {
                let error = format!("{e:#}");
                tracing::warn!(child = id, "subagent could not start: {error}");
                if let Some((parent, view, end)) = self.children.finish(id, ChildStatus::Failed, Some(error), String::new()) {
                    self.child_event(&parent, &view);
                    let _ = self.notify(&parent, &render(&view, Some(&end), MAX_OUTPUT_CHARS)).await;
                }
            }
        }
    }

    /// Follow the turn of a started child in its own task. A plain function, not an async
    /// one: the task's type must not be part of the futures that start children (they
    /// would refer to each other, and such a future is never `Send`).
    fn watch_child(self: &Arc<Self>, id: String, handle: TurnHandle) {
        let this = self.clone();
        let behind = self.children.behind(&id);
        tokio::spawn(scope(behind, async move { this.child_ended(&id, handle.wait().await).await }));
    }

    /// The child's turn ended: start the next in the queue, tell the parent (a cancelled
    /// child tells nobody: it was stopped on purpose), then tell the UI, so that whoever
    /// hears a child ended knows its parent was told.
    async fn child_ended(self: &Arc<Self>, id: &str, result: TurnResult) {
        let result = self.settle(id, result).await;
        let answer = self.answer(id).await;
        let (mut status, mut output) = match result.status {
            TurnStatus::Completed => (ChildStatus::Done, answer),
            TurnStatus::Failed => (ChildStatus::Failed, if answer.is_empty() { result.text.trim().to_string() } else { answer }),
            TurnStatus::Cancelled => (ChildStatus::Cancelled, String::new()),
        };
        // A profile with an answer shape: checked here, asked for once more when it does not follow (agents.md section 12).
        let mut detail = String::new();
        if let Some(contract) = self.children.job(id).filter(|_| status == ChildStatus::Done).and_then(|job| job.contract) {
            match self.hold_to_contract(id, &contract, std::mem::take(&mut output)).await {
                Some(checked) => (output, detail) = (checked.output, checked.detail),
                None => status = ChildStatus::Cancelled,
            }
        }
        // A report of a child a phone wrote to carries its words. Before the end is known: whoever waits for it reads the report as a result.
        let words = self.children.behind(id).or_else(|| crate::audit::remote::of_words(&self.children.words(id)));
        if let Some((parent, _, _, _)) = self.children.get(id).filter(|_| status != ChildStatus::Cancelled) {
            self.wrote_into(&parent, words.clone());
        }
        let Some((parent, view, end)) = self.children.finish_with(id, status, result.error, output, detail) else { return };
        self.pump_children().await;
        if status != ChildStatus::Cancelled {
            // What is left of today's budget, when the child's model has a price (agents.md section 2a).
            let budget = self.budget_line(&parent, self.children.ran_on(id).as_deref()).await;
            let text = render(&view, Some(&end), MAX_OUTPUT_CHARS) + &budget.map(|l| format!("{l}\n")).unwrap_or_default();
            let _ = crate::audit::remote::with_words(words, self.notify(&parent, &text)).await;
        }
        self.child_event(&parent, &view);
    }

    /// The last answer of the session: its last assistant message with text.
    async fn answer(&self, session_id: &str) -> String {
        let messages = self.messages(session_id).await.unwrap_or_default();
        messages.iter().rev().find(|m| m.role == Role::Assistant && !m.content.trim().is_empty()).map(|m| m.content.trim().to_string()).unwrap_or_default()
    }

    pub(super) async fn pump_children(self: &Arc<Self>) {
        while let Some(next) = self.children.next_queued() {
            self.launch_child(&next).await;
        }
    }

    /// Store `text` in `session_id` as a message of role user with `Via::Agent` (agents.md
    /// section 3): an idle session gets a turn with it, a running one gets it as steering at
    /// its next model request. Stored only, with no turn, in a session nobody is at (a
    /// task, an alert, a Telegram chat), and in an idle one that ran on its own often
    /// enough. Whether a turn started.
    pub async fn notify(self: &Arc<Self>, session_id: &str, text: &str) -> anyhow::Result<bool> {
        let state = self.state(session_id).await?;
        // Two statements: a guard of the session's locks is never held across an await.
        let at_session = interactive(&*state.meta.lock().await);
        let own_turns = auto_turns(&state.messages.lock().await);
        // Stored only: a session nobody is at, or an idle one that ran on its own often enough.
        if !at_session || (state.is_idle() && own_turns >= MAX_AUTO_TURNS) {
            self.wrote_into(session_id, crate::audit::remote::words());
            return self.push_messages(session_id, &state, vec![Message::user(text).with_via(Via::Agent)]).await.map(|_| false);
        }
        // Idle: a new turn. Running: steering at its next model request.
        Ok(matches!(self.send(session_id, text.to_string(), Via::Agent).await?, SendOutcome::Started { .. }))
    }

    /// A tool call of `session_id` started: a child tells where it is (steering.md section 2), and a call of a parent on a file a
    /// running child touched too is noted (context.md section 5).
    pub(crate) fn live_start(&self, session_id: &str, name: &str, input: &serde_json::Value, summary: &str) {
        let touched = live::touched(name, input);
        self.tap_call(session_id, name, &input.to_string(), touched.clone());
        if !self.is_child(session_id) {
            if let Some((path, true)) = &touched {
                if let Some((title, id)) = self.children.clash(session_id, path) {
                    self.notes.push(session_id, notes::NoteKind::Clash, path, notes::clash(&title, &id, path));
                }
            }
        }
        if let Some((parent, view)) = self.children.note_call(session_id, name, input, summary) {
            self.child_event(&parent, &view);
        }
    }

    /// The call ended.
    pub(crate) fn live_end(&self, session_id: &str, name: &str, summary: &str, status: crate::protocol::ToolCallStatus, output: &str) {
        if let Some((parent, view)) = self.children.note_result(session_id, name, summary, status, output) {
            self.child_event(&parent, &view);
        }
    }

    /// The children of `parent`, in the order they were started.
    pub fn children_of(&self, parent: &str) -> Vec<ChildView> {
        self.children.views(parent)
    }

    /// The session that started `session_id` as a subagent or a coder run, when it is one (workflows.md section 14.1).
    pub fn parent_of(&self, session_id: &str) -> Option<String> {
        self.children.get(session_id).map(|(parent, ..)| parent)
    }

    /// A child of `parent` by id: how it is now, how it ended, and a receiver that sees the end.
    pub fn child_of(&self, parent: &str, id: &str) -> Option<(ChildView, Option<End>, watch::Receiver<Option<End>>)> {
        let (owner, view, end, rx) = self.children.get(id)?;
        (owner == parent).then_some((view, end, rx))
    }

    /// A copy of what the daemon recorded of the running child `id` of `parent` (tickets.md section 15.1): taken in one short look.
    pub fn worker_pulse(&self, parent: &str, id: &str) -> Option<Pulse> {
        self.children.pulse(parent, id)
    }

    /// `agent_stop`: cancel the running turn of a child of `parent`; a queued child never starts.
    pub async fn cancel_child(self: &Arc<Self>, parent: &str, id: &str) -> Result<ChildStatus, String> {
        match self.child_of(parent, id) {
            None => Err(format!("no subagent '{id}' belongs to this session")),
            Some((view, _, _)) if view.status == ChildStatus::Queued => {
                self.cancel_waiting(|other| other == id);
                Ok(ChildStatus::Cancelled)
            }
            Some((view, _, _)) if view.status == ChildStatus::Running && self.children.is_coder(id) => {
                self.stop_coder(id).await;
                Ok(ChildStatus::Cancelled)
            }
            Some((view, _, _)) if view.status == ChildStatus::Running => {
                self.children.ask_stop(id);
                self.cancel(id).await;
                Ok(ChildStatus::Cancelled)
            }
            Some((view, _, _)) => Err(format!("the subagent already ended ({})", view.status.label())),
        }
    }

    /// The queued children that `pick` names never start. How many.
    pub(super) fn cancel_waiting(&self, pick: impl Fn(&str) -> bool) -> usize {
        let mut told = Vec::new();
        for id in self.children.queued().into_iter().filter(|id| pick(id)) {
            if let Some((parent, view, _)) = self.children.finish(&id, ChildStatus::Cancelled, None, String::new()) {
                told.push((parent, view));
            }
        }
        let n = told.len();
        for (parent, view) in &told {
            self.child_event(parent, view);
        }
        n
    }

    /// The kill switch: no child waiting for a slot starts after it.
    pub(crate) fn cancel_queued_children(&self) -> usize {
        self.children.ask_stop_all();
        self.cancel_waiting(|_| true)
    }

    /// `DELETE /api/sessions/:id` (agents.md section 2): cancels and deletes the children of the session too.
    pub async fn delete_session(self: &Arc<Self>, id: &str) -> anyhow::Result<()> {
        let children: Vec<String> = self.store.list().await?.into_iter().filter(|m| m.parent.as_deref() == Some(id)).map(|m| m.id).collect();
        for child in &children {
            let _ = self.cancel_child(id, child).await;
        }
        self.cancel(id).await;
        for sid in children.iter().map(String::as_str).chain(std::iter::once(id)) {
            let _ = tokio::time::timeout(END_GRACE, self.wait_idle(sid)).await;
            self.forget(sid);
            self.store.delete(sid).await?;
            self.recording_removed(sid);
            self.remove_results(sid);
            self.remove_answer(sid).await;
        }
        Ok(())
    }
}
