//! The end of a turn is part of the conversation (api.md section 21): `meta.lastTurn` is written when a turn starts and when it ends,
//! a daemon that starts marks the turns it cut off, and `retry` goes on from the stored history.

use std::sync::Arc;

use chrono::Utc;

use super::notice::ErrorClass;
use super::state::{SessionState, TurnInput};
use super::{Agent, SendOutcome};
use crate::protocol::{Role, TurnStatus, Via};
use crate::session::last_turn::{LastStatus, LastTurn, ERROR_CHARS, RESTARTED};
use crate::util::truncate_str;

/// Why `Agent::retry` did not start a turn.
#[derive(Debug)]
pub enum RetryRefused {
    /// A turn runs (409).
    Running,
    /// The history does not end where a model can go on (400).
    Nothing(String),
    Other(anyhow::Error),
}

impl std::fmt::Display for RetryRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Running => f.write_str("the conversation is running: stop it first"),
            Self::Nothing(why) => f.write_str(why),
            Self::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl Agent {
    /// Written at the start of a turn: the old end is gone, and a restart can tell this turn was cut off.
    pub(super) async fn turn_began(&self, session_id: &str, turn_id: &str, state: &SessionState, by_owner: bool) {
        state.asked.lock().unwrap().clear();
        // Work the owner stopped stays paused (agent-loop.md H.2a): read before the new record replaces the old one, and kept in it.
        let pause = super::paused::Pause::at_start(state.meta.lock().await.last_turn.as_ref());
        *state.pause.lock().unwrap() = pause;
        // The owner's Stop mark is not cleared here: a Stop between the turn's token and this line still pauses; `turn_ended` takes it.
        let last = LastTurn { turn_id: turn_id.into(), status: LastStatus::Running, error: None, class: None, model: String::new(), at: Utc::now(), paused: pause.carries(), by_owner, started_by: state.started_by() };
        self.keep_last(session_id, state, last).await;
    }

    /// Written at the end of a turn, before `turnFinished` goes out.
    pub(super) async fn turn_ended(&self, session_id: &str, turn_id: &str, state: &SessionState, status: TurnStatus, error: Option<&str>) {
        let status = match status {
            TurnStatus::Completed => LastStatus::Completed,
            TurnStatus::Failed => LastStatus::Failed,
            TurnStatus::Cancelled => LastStatus::Cancelled,
        };
        // An error text is the provider's: plain, redacted, cut.
        let error = error.map(|e| self.redacted(truncate_str(e.trim(), ERROR_CHARS)));
        let class = error.as_deref().filter(|_| status == LastStatus::Failed).map(|e| ErrorClass::of(e).name().to_string());
        let model = state.asked.lock().unwrap().clone();
        // The owner's own Stop pauses; a cancel by a time limit, a parent or a deletion does not.
        // The mark is taken at every end (not only a cancelled one), so none is left for the next turn.
        let owner_stopped = state.owner_stop.swap(false, std::sync::atomic::Ordering::Relaxed);
        let stopped = status == LastStatus::Cancelled && owner_stopped;
        let paused = state.pause.lock().unwrap().carries() || stopped;
        let by_owner = state.meta.lock().await.last_turn.as_ref().is_some_and(|l| l.turn_id == turn_id && l.by_owner);
        self.keep_last(session_id, state, LastTurn { turn_id: turn_id.into(), status, error, class, model, at: Utc::now(), paused, by_owner, started_by: state.started_by() }).await;
    }

    async fn keep_last(&self, session_id: &str, state: &SessionState, last: LastTurn) {
        let mut meta = state.meta.lock().await;
        let before = meta.last_turn.replace(last);
        if let Err(e) = self.store.save_meta(&meta).await {
            tracing::warn!(session_id, "the end of the turn could not be saved: {e:#}");
            meta.last_turn = before;
        }
    }

    /// At the start of the daemon: a turn that was running is over, and says so. Returns how many were marked.
    pub async fn mark_interrupted_turns(&self) -> usize {
        let Ok(all) = self.store.list().await else { return 0 };
        let mut marked = 0;
        for mut meta in all {
            let Some(last) = meta.last_turn.as_mut().filter(|l| l.status == LastStatus::Running) else { continue };
            last.status = LastStatus::Failed;
            last.error = Some(RESTARTED.into());
            last.class = Some(ErrorClass::Other.name().into());
            if self.store.save_meta(&meta).await.is_ok() {
                marked += 1;
            }
        }
        marked
    }

    /// A turn on the stored history, without a new message: the last stored message is the owner's, or the tool calls (and their results)
    /// of a turn that was cut off.
    pub async fn retry(self: &Arc<Self>, session_id: &str) -> Result<SendOutcome, RetryRefused> {
        let state = self.state(session_id).await.map_err(RetryRefused::Other)?;
        if !state.is_idle() {
            return Err(RetryRefused::Running);
        }
        let (limit_ended, by_owner) = state.meta.lock().await.last_turn.as_ref().map_or((false, false), |l| {
            (l.status == LastStatus::Failed && l.error.as_deref().is_some_and(super::limit::is_limit_error), l.by_owner)
        });
        let messages = state.messages.lock().await;
        let Some(last) = messages.last() else { return Err(RetryRefused::Nothing("there is nothing to try again: the conversation is empty".into())) };
        let goes_on = match last.role {
            Role::User | Role::Tool => true,
            Role::Assistant => !last.tool_calls.is_empty(),
        };
        // A turn that stopped at its request limit ends with an answer (the account) and can still go on (api.md section 21).
        let at_limit = !goes_on && limit_ended;
        if !goes_on && !at_limit {
            return Err(RetryRefused::Nothing("there is nothing to try again: the last message is an answer".into()));
        }
        let (text, via) = messages.iter().rev().find(|m| m.is_user_turn()).map(|m| (m.content.clone(), m.via)).unwrap_or_default();
        drop(messages);
        // The go-on note is stored by the turn that starts (at its first request), so a retry that starts none stores nothing.
        // The turn stays what it was: a report's is not the owner's because they pressed the button. The owner's own goes on in the window.
        let owners = matches!(via, Via::Text | Via::Voice | Via::Telegram);
        let via = if owners { Via::Text } else { via };
        let input = TurnInput { text, via, system_suffix: None, images: Vec::new(), resume: true, after_limit: at_limit, by_owner: by_owner && owners, diagram_edit: None, remote: crate::audit::remote::current(), words: None };
        self.clone().start(session_id, input).await.map_err(|e| match e.downcast_ref::<RetryRefused>() {
            Some(RetryRefused::Running) => RetryRefused::Running,
            _ => RetryRefused::Other(e),
        })
    }
}

impl std::error::Error for RetryRefused {}
