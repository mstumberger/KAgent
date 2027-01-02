//! Sending input to a session, starting a turn and the notes before a request; moved from agent/mod.rs.

use std::sync::Arc;

use super::state::{SessionState, Taken, TurnInput};
use super::routes::WalkAsk;
use super::{last_turn, notes, Agent, SendOutcome, TurnOpts, NO_CHAT_MODEL};
use crate::protocol::{Message, Via};

impl Agent {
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
        let input = TurnInput { text: input, via, system_suffix: opts.system_suffix, images: opts.images, resume: false, after_limit: false, by_owner: opts.by_owner, diagram_edit: opts.diagram_edit, remote: crate::audit::remote::current(), words: crate::audit::remote::words() };
        Box::pin(async move {
            // Before the turn starts (plan-todo.md section 2), so its first call is restricted too.
            if plan {
                this.set_planning(&sid, true).await?;
            }
            this.start(&sid, input).await
        })
    }

    /// Why a turn of `session_id` would end before it stores its message: the checks of the loop, with nothing written or said.
    /// For a sender that must not lose what it sends (diagrams.md section 13.6); `None`: the turn can start.
    pub async fn turn_refusal(&self, session_id: &str) -> anyhow::Result<Option<String>> {
        let state = self.state(session_id).await?;
        let mut turn = self.turn_context(session_id, &state, "").await;
        turn.estimate = true;
        let project = turn.project.clone();
        let mut config = (self.config)(turn);
        self.apply_job(session_id, &mut config);
        self.apply_choice(session_id, &state, &mut config, true).await;
        if config.model_ref.trim().is_empty() {
            return Ok(Some(NO_CHAT_MODEL.into()));
        }
        // A route with nothing usable (routes.md section 3).
        let walk = self.routes().map(|r| r.peek(&WalkAsk { session_id, turn_id: "", model_ref: &config.model_ref, fallback_ref: &config.fallback_model_ref, unattended: false, project: project.as_deref() }));
        Ok(walk.filter(|w| w.steps.is_empty()).and_then(|w| w.refuse))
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
            Taken::Out => anyhow::bail!(crate::audit::remote::REVOKED),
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
    pub(super) async fn push_notes(&self, session_id: &str, state: &SessionState, model_ref: &str, turn_start: bool) -> anyhow::Result<()> {
        self.clock_check(session_id, chrono::Local::now(), turn_start, model_ref);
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
}
