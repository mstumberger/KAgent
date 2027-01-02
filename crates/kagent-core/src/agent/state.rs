//! Per-session state and the session map: the running turn, the input queued behind
//! it, the hand-over from one turn to the next, and the session history.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::title;
use crate::permission::{ApprovalDecision, ApprovalKind};
use crate::protocol::{AgentEvent, Message, Via};
use crate::session::SessionMeta;
use crate::todo::{TodoItem, TodoItemInput};

use super::{Agent, TurnResult};

pub(crate) struct SessionState {
    pub meta: tokio::sync::Mutex<SessionMeta>,
    pub messages: tokio::sync::Mutex<Vec<Message>>,
    /// The running turn's token; `None` while the session is idle.
    pub running: Mutex<Option<CancellationToken>>,
    /// The Paired device that started the running turn, and whether that turn was stopped because the device is out (`behind.rs`).
    pub behind: Mutex<super::behind::Behind>,
    /// Input that arrived while a turn runs, drained at the next model-request boundary.
    pub pending: Mutex<VecDeque<TurnInput>>,
    /// The turn that settled last (`None` until one has).
    pub settled: watch::Sender<Option<TurnResult>>,
    /// The prompt tokens of the last model response, for the compaction trigger
    /// (compaction.md section 6); 0 after a compaction and until the next response.
    pub last_input_tokens: std::sync::atomic::AtomicU64,
    /// The task file is to be given to the model at its next request (agent-loop.md E.3): a compaction ran, or a turn began.
    pub task_note_due: std::sync::atomic::AtomicBool,
    /// The model the running turn asked last (what `lastTurn.model` says).
    pub asked: Mutex<String>,
    /// What the last answered model request carried (context.md section 2); a compaction drops it.
    pub context: Mutex<Option<(super::context_view::ContextUsage, super::context_detail::ContextDetail)>>,
    /// Work the owner stopped (agent-loop.md H.2a), for the running turn: set when it begins, decided by the owner's words.
    pub pause: Mutex<super::paused::Pause>,
    /// The owner stopped the running turn (`Agent::stop_by_owner`, stop-all): its end pauses the work (agent-loop.md H.2a).
    pub owner_stop: std::sync::atomic::AtomicBool,
}

/// What starts a turn, and what waits in the queue behind a running one.
#[derive(Clone)]
pub(crate) struct TurnInput {
    pub text: String,
    pub via: Via,
    /// `TurnOpts::system_suffix` of this input: with the queued input it goes into
    /// the prompt of the running turn, from its next model request on.
    pub system_suffix: Option<String>,
    /// The images of the message, stored with the session (vision.md section 1).
    pub images: Vec<crate::protocol::ImageRef>,
    /// A turn on the stored history: the owner's message is already there and is not appended again (`Agent::retry`).
    pub resume: bool,
    /// "Continue" after the request limit (`Agent::retry`): the turn stores the go-on note at its first request (context.md section 5).
    pub after_limit: bool,
    /// `TurnOpts::by_owner`; of a turn tried again: the stored turn's (`LastTurn::by_owner`).
    pub by_owner: bool,
    /// `TurnOpts::diagram_edit`.
    pub diagram_edit: Option<Box<crate::protocol::DiagramEdit>>,
    /// The Paired device that sent it (remote.md section 13): behind the turn it starts, `None` for the machine itself.
    pub remote: Option<crate::audit::remote::RemoteOrigin>,
    /// The Paired device whose words are in it, when the machine itself sends it (the report of a subagent a phone wrote to).
    pub words: Option<crate::audit::remote::RemoteOrigin>,
}

/// What `take` did with a sent input.
pub(crate) enum Taken {
    /// Started a turn under this cancellation token.
    Turn(CancellationToken),
    /// Queued behind the running turn.
    Queued,
    /// Refused: the device that sent it is out (remote.md section 10).
    Out,
}

impl SessionState {
    pub fn new(meta: SessionMeta, messages: Vec<Message>) -> Self {
        Self {
            meta: tokio::sync::Mutex::new(meta),
            messages: tokio::sync::Mutex::new(messages),
            running: Mutex::new(None),
            behind: Default::default(),
            pending: Mutex::new(VecDeque::new()),
            settled: watch::channel(None).0,
            last_input_tokens: std::sync::atomic::AtomicU64::new(0),
            task_note_due: std::sync::atomic::AtomicBool::new(false),
            asked: Mutex::new(String::new()),
            context: Mutex::new(None),
            pause: Mutex::new(Default::default()),
            owner_stop: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Start a turn, or queue the input when one is running.
    pub fn take(&self, input: &TurnInput) -> Taken {
        let mut running = self.running.lock().unwrap();
        // Under the lock a revoke's search takes: the input is refused here, or the search finds it.
        if input.is_out() {
            return Taken::Out;
        }
        if running.is_some() {
            // From now on, not from when it is read: the note of a new message can come before it.
            self.join(input);
            self.pending.lock().unwrap().push_back(input.clone());
            return Taken::Queued;
        }
        Taken::Turn(self.begin(&mut running, input))
    }

    /// Record the settled turn and make the session idle, or hand the queue over to a
    /// new turn. Both happen under one lock, so `is_idle` is never true in between.
    pub fn settle(&self, result: TurnResult) -> Option<(TurnInput, CancellationToken)> {
        self.hand_over(Some(result))
    }

    fn hand_over(&self, result: Option<TurnResult>) -> Option<(TurnInput, CancellationToken)> {
        let mut running = self.running.lock().unwrap();
        *running = None;
        // `send_replace`, not `send`: `send` drops the value when nobody is waiting
        // yet, and a later `wait_idle` must still get this turn's result.
        self.settled.send_replace(result);
        let mut pending = self.pending.lock().unwrap();
        pending.retain(|input| !input.is_out());
        pending.pop_front().map(|input| {
            let token = self.begin(&mut running, &input);
            (input, token)
        })
    }

    /// Keep turns out of an idle session: what is sent from now on is queued, as behind a turn. `false`: it is not idle.
    pub(super) fn claim(&self) -> bool {
        let mut running = self.running.lock().unwrap();
        let idle = running.is_none() && self.pending.lock().unwrap().is_empty();
        if idle {
            *running = Some(CancellationToken::new());
        }
        idle
    }

    /// The end of `claim`: idle again, or the turn of what was sent meanwhile. The result of the last turn stays what it was.
    pub(super) fn release(&self) -> Option<(TurnInput, CancellationToken)> {
        let last = self.settled.borrow().clone();
        self.hand_over(last)
    }

    /// No running turn and nothing queued.
    pub fn is_idle(&self) -> bool {
        let running = self.running.lock().unwrap();
        running.is_none() && self.pending.lock().unwrap().is_empty()
    }
}

impl Agent {
    pub(crate) async fn state(&self, session_id: &str) -> anyhow::Result<Arc<SessionState>> {
        if let Some(s) = self.sessions.lock().unwrap().get(session_id) {
            return Ok(s.clone());
        }
        let meta = self.store.meta(session_id).await?;
        let messages = self.store.load_messages(session_id).await?;
        let planning = meta.planning;
        self.folders.set(session_id, meta.project.clone());
        // What is left out, its parents' too, is known before anybody can find the session loaded (nothing of it is declared or run
        // without). A parent that cannot be read stops no reading of the conversation: every call of it is refused (`left_out.rs`).
        if let Err(why) = self.load_left_out(session_id).await {
            tracing::warn!(session = %session_id, "{why}");
        }
        let state = Arc::new(SessionState::new(meta, messages));
        let state = self
            .sessions
            .lock()
            .unwrap()
            .entry(session_id.to_string())
            .or_insert(state)
            .clone();
        // Plan mode is in the meta, so it outlives a daemon restart: the engine follows it.
        self.permissions.set_planning(session_id, planning);
        Ok(state)
    }

    pub async fn messages(&self, session_id: &str) -> anyhow::Result<Vec<Message>> {
        Ok(self.state(session_id).await?.messages.lock().await.clone())
    }

    pub async fn is_running(&self, session_id: &str) -> bool {
        match self.state(session_id).await {
            Ok(s) => s.running.lock().unwrap().is_some(),
            Err(_) => false,
        }
    }

    /// Any session has a turn running (screen watch waits for it: screen-watch.md section 5).
    pub fn any_running(&self) -> bool {
        self.sessions.lock().unwrap().values().any(|s| s.running.lock().unwrap().is_some())
    }

    /// The model each running turn asked last: a model of one of these is in use (resources.md section 3).
    pub fn models_in_turns(&self) -> Vec<String> {
        let sessions = self.sessions.lock().unwrap();
        let running = sessions.values().filter(|s| s.running.lock().unwrap().is_some());
        running.map(|s| s.asked.lock().unwrap().clone()).filter(|m| !m.is_empty()).collect()
    }

    pub fn forget(&self, session_id: &str) {
        self.folders.forget(session_id);
        self.forget_left_out(session_id);
        if let Some(s) = self.sessions.lock().unwrap().remove(session_id) {
            if let Some(c) = s.running.lock().unwrap().take() {
                c.cancel();
            }
        }
        self.permissions.set_planning(session_id, false);
        self.children.forget(session_id);
        self.notes.forget(session_id);
        self.side_forget(session_id);
        self.clear_found(session_id);
        crate::tools::seen::forget(session_id);
        self.forget_conduct(session_id); // and the results
    }

    pub async fn cancel(&self, session_id: &str) -> bool {
        let Ok(s) = self.state(session_id).await else { return false };
        let token = s.running.lock().unwrap().clone();
        match token {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }

    /// What the daemon does before anything is cancelled: a queue that starts work by itself is paused (factory.md section 12.6).
    pub fn set_on_stop_all(&self, f: Arc<dyn Fn() + Send + Sync>) {
        *self.on_stop_all.lock().unwrap() = Some(f);
    }

    /// Kill switch: cancel every running turn (a subagent's too); returns how many. The
    /// subagents waiting for a slot never start, and every background task is killed.
    pub async fn stop_all(self: &Arc<Self>) -> usize {
        let told = self.on_stop_all.lock().unwrap().clone();
        if let Some(f) = told {
            f();
        }
        // First the waiting ones, so none of them starts when a running subagent ends.
        self.cancel_queued_children();
        self.side_stop_all();
        self.cancel_running_coders().await;
        let _ = crate::tools::background::Background::shared().stop_all();
        // The project's checks a workflow run is running (workflows.md section 16.4): their process groups go too.
        let _ = self.checks.stop_all();
        if let Some(source) = self.tools.source() {
            source.stop_all().await;
        }
        let sessions: Vec<Arc<SessionState>> = self.sessions.lock().unwrap().values().cloned().collect();
        let mut n = 0;
        for s in sessions {
            // Cancel but leave the token in place: the turn task clears it once it has
            // actually unwound, so no new turn can start on top of a dying one.
            // The owner's kill switch: the work of their conversations is paused (agent-loop.md H.2a), and only where a running
            // turn is cancelled here; the mark goes on before the cancel, so the turn's end sees it.
            let pausable = super::paused::pausable(&s.meta.lock().await.origin);
            if let Some(t) = s.running.lock().unwrap().as_ref() {
                if !t.is_cancelled() {
                    if pausable {
                        s.owner_stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    t.cancel();
                    n += 1;
                }
            }
        }
        n
    }

    /// Append messages from outside the loop (voice transcripts) to the history.
    pub async fn append_external(&self, session_id: &str, messages: Vec<Message>) -> anyhow::Result<()> {
        let state = self.state(session_id).await?;
        self.wrote_into(session_id, crate::audit::remote::words());
        self.push_messages(session_id, &state, messages).await
    }

    /// The session's todo list (plan-todo.md section 1); empty while it has none.
    pub async fn todo(&self, session_id: &str) -> anyhow::Result<Vec<TodoItem>> {
        Ok(self.state(session_id).await?.meta.lock().await.todo.clone())
    }

    /// Replace the session's todo list with `items`, normalised as `todo_write` does:
    /// in the session's meta, in its file, and as a `todoUpdated` event. A list that is
    /// refused (`todo::normalise`) changes nothing.
    pub async fn set_todo(&self, session_id: &str, items: Vec<TodoItemInput>) -> anyhow::Result<Vec<TodoItem>> {
        let items = crate::todo::normalise(items)?;
        // A running turn is told of the new list.
        self.wrote_into(session_id, crate::audit::remote::words());
        let state = self.state(session_id).await?;
        let mut meta = state.meta.lock().await;
        let before = std::mem::replace(&mut meta.todo, items.clone());
        // A list that is all done ends the approved plan (plan-todo.md section 2).
        let plan = if crate::plan::todo_done(&items) { meta.approved_plan.take() } else { None };
        if let Err(e) = self.store.save_meta(&meta).await {
            meta.todo = before;
            if plan.is_some() {
                meta.approved_plan = plan;
            }
            return Err(e);
        }
        // Sent under the lock that stored the list, so the events reach the UI in the
        // order the lists were stored.
        let _ = self.events.send(AgentEvent::TodoUpdated { session_id: session_id.into(), items: items.clone() });
        Ok(items)
    }

    /// Whether the session is in plan mode (plan-todo.md section 2).
    pub async fn planning(&self, session_id: &str) -> anyhow::Result<bool> {
        Ok(self.state(session_id).await?.meta.lock().await.planning)
    }

    /// Put the session in or out of plan mode and say whether the flag changed. Leaving it
    /// also denies the plan cards of the session that still wait for an answer, so a running
    /// turn goes on in the normal mode instead of waiting for the card of a cancelled plan.
    pub async fn set_planning(&self, session_id: &str, active: bool) -> anyhow::Result<bool> {
        self.change_planning(session_id, active, crate::plan::PLAN_CANCELLED).await
    }

    async fn change_planning(&self, session_id: &str, active: bool, why: &str) -> anyhow::Result<bool> {
        let state = self.state(session_id).await?;
        let mut meta = state.meta.lock().await;
        if meta.planning == active {
            return Ok(false);
        }
        meta.planning = active;
        if let Err(e) = self.store.save_meta(&meta).await {
            meta.planning = !active;
            return Err(e);
        }
        drop(meta);
        // After the file: the engine and the UI never see a flag the file does not have.
        self.permissions.set_planning(session_id, active);
        if !active {
            for request in self.broker.pending() {
                if request.kind == ApprovalKind::Plan && request.session_id == session_id {
                    self.broker.resolve(&request.request_id, ApprovalDecision::Deny { reason: Some(why.to_string()) }, crate::permission::ApprovalVia::Click);
                }
            }
        }
        let _ = self.events.send(AgentEvent::PlanUpdated { session_id: session_id.into(), active });
        Ok(true)
    }

    /// The owner approved `text` as the plan of `session_id` (`plan_exit`): plan mode off,
    /// the plan saved under `plans_dir` and kept in the meta as `approvedPlan`, which the
    /// prompt of every later request of the session carries. Plan mode ends even when the
    /// plan cannot be stored: the owner approved it.
    pub async fn approve_plan(&self, session_id: &str, plans_dir: &Path, text: &str) -> anyhow::Result<crate::plan::ApprovedPlan> {
        self.change_planning(session_id, false, crate::plan::PLAN_SUPERSEDED).await?;
        let path = crate::plan::save(plans_dir, session_id, text).await?;
        let plan = crate::plan::ApprovedPlan { path: path.display().to_string(), text: text.to_string(), approved_at: Some(chrono::Utc::now()) };
        let state = self.state(session_id).await?;
        let mut meta = state.meta.lock().await;
        let before = meta.approved_plan.replace(plan.clone());
        if let Err(e) = self.store.save_meta(&meta).await {
            meta.approved_plan = before;
            return Err(e);
        }
        // The page learns of the approval at once, not at the end of the turn (the Plan section).
        let _ = self.events.send(AgentEvent::SessionMetaChanged { session_id: session_id.into(), meta: Box::new(meta.clone()) });
        Ok(plan)
    }

    /// The approved plan the next request carries, read under the meta's lock: one that is
    /// 24 h old is dropped from the meta here (plan-todo.md section 2).
    pub(super) async fn current_plan(&self, state: &SessionState) -> (bool, Option<crate::plan::ApprovedPlan>) {
        let mut meta = state.meta.lock().await;
        if meta.approved_plan.as_ref().is_some_and(|p| p.expired_at(chrono::Utc::now())) {
            let before = meta.approved_plan.take();
            if let Err(e) = self.store.save_meta(&meta).await {
                tracing::warn!(session_id = %meta.id, "the expired plan could not be dropped: {e:#}");
                meta.approved_plan = before;
                return (meta.planning, None);
            }
        }
        (meta.planning, meta.approved_plan.clone())
    }

    /// The approved plan of `session_id` as the next request would carry it.
    pub async fn approved_plan(&self, session_id: &str) -> anyhow::Result<Option<crate::plan::ApprovedPlan>> {
        let state = self.state(session_id).await?;
        Ok(self.current_plan(&state).await.1)
    }

    /// Add messages to the session: the file first, then memory, the meta (count,
    /// title) and the UI events.
    pub(super) async fn push_messages(&self, session_id: &str, state: &SessionState, messages: Vec<Message>) -> anyhow::Result<()> {
        if messages.is_empty() {
            return Ok(());
        }
        self.store.append(session_id, &messages).await?;
        state.messages.lock().await.extend(messages.iter().cloned());
        let mut meta = state.meta.lock().await;
        meta.message_count += messages.len();
        meta.updated_at = chrono::Utc::now();
        if let Some(t) = self.refined.lock().unwrap().remove(session_id) {
            // A title the owner chose is not replaced by the automatic one.
            if !meta.renamed {
                meta.title = t;
            }
        }
        if title::is_placeholder(&meta.title) && !meta.renamed {
            if let Some(first) = messages.iter().find(|m| m.is_user_turn() && title::meaningful(&m.content)) {
                if let Some(q) = title::quick_title(&first.content) {
                    meta.title = q;
                    let _ = self.events.send(AgentEvent::SessionUpdated { session_id: session_id.into(), title: meta.title.clone() });
                    self.refine_title(session_id, first.content.clone());
                }
            }
        }
        self.store.save_meta(&meta).await?;
        drop(meta);
        for m in messages {
            let _ = self.events.send(AgentEvent::MessageAppended { session_id: session_id.into(), message: m });
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
