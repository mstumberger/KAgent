//! The goal of a conversation in its meta, and a turn that starts only when the conversation is idle (session-goal.md sections 3 and 5).

use std::sync::Arc;

use super::state::{SessionState, Taken, TurnInput};
use super::{Agent, TurnHandle};
use crate::goal::Goal;
use crate::protocol::{AgentEvent, Via};

impl SessionState {
    /// Start a turn only when none runs; `None` when one does. Nothing is queued.
    pub fn take_idle(&self, input: &TurnInput) -> Option<Taken> {
        let mut running = self.running.lock().unwrap();
        if input.is_out() {
            return Some(Taken::Out);
        }
        if running.is_some() {
            return None;
        }
        Some(Taken::Turn(self.begin(&mut running, input)))
    }
}

impl Agent {
    pub async fn goal(&self, session_id: &str) -> anyhow::Result<Option<Goal>> {
        Ok(self.state(session_id).await?.meta.lock().await.goal.clone())
    }

    /// Change the goal under the lock of the meta: `change` says whether it changed anything. Stored, and told as `sessionMetaChanged`;
    /// when it cannot be stored nothing has changed.
    pub async fn change_goal(&self, session_id: &str, change: impl FnOnce(&mut Option<Goal>) -> bool + Send) -> anyhow::Result<bool> {
        let state = self.state(session_id).await?;
        let mut meta = state.meta.lock().await;
        let before = meta.goal.clone();
        if !change(&mut meta.goal) {
            meta.goal = before;
            return Ok(false);
        }
        if let Err(e) = self.store.save_meta(&meta).await {
            meta.goal = before;
            return Err(e);
        }
        let _ = self.events.send(AgentEvent::SessionMetaChanged { session_id: session_id.into(), meta: Box::new(meta.clone()) });
        Ok(true)
    }

    /// Start a turn only when none runs: the text is never queued into a running turn. `None`: one runs.
    pub async fn send_idle(self: &Arc<Self>, session_id: &str, text: String, via: Via) -> anyhow::Result<Option<(String, TurnHandle)>> {
        let state = self.state(session_id).await?;
        let input = TurnInput { text, via, system_suffix: None, images: Vec::new(), resume: false, after_limit: false, by_owner: false, diagram_edit: None, remote: None, words: None };
        match state.take_idle(&input) {
            Some(Taken::Turn(cancel)) => {
                let turn_id = uuid::Uuid::new_v4().to_string();
                let handle = self.spawn_turn(session_id, turn_id.clone(), input, state, cancel);
                Ok(Some((turn_id, handle)))
            }
            _ => Ok(None),
        }
    }
}

impl Agent {
    /// The owner resumed the goal after his Stop: the mark that keeps every turn not of his to words only is taken off.
    pub async fn clear_stop(&self, session_id: &str) -> anyhow::Result<()> {
        let state = self.state(session_id).await?;
        let mut meta = state.meta.lock().await;
        if let Some(last) = meta.last_turn.as_mut().filter(|l| l.paused) {
            last.paused = false;
            self.store.save_meta(&meta).await?;
        }
        Ok(())
    }
}
