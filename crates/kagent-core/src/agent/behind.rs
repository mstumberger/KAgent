//! The Paired device behind a turn (remote.md section 10.2): kept with the running turn, and the turns of a device that is out are stopped.
//! SECURITY: a revoke ends the stay of the device first and searches then. A turn is started under the lock this search takes, after it asked
//! for the stay; so it does not start, or it is found.

use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};

use tokio_util::sync::CancellationToken;

use super::state::{SessionState, TurnInput};
use super::Agent;
use crate::audit::remote::{is_out, Pick, RemoteOrigin, REVOKED};
use crate::protocol::TurnStatus;

#[derive(Default)]
pub(crate) struct Behind {
    by: Option<RemoteOrigin>,
    /// The turn was stopped because `by` is out.
    revoked: bool,
}

/// How much was stopped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoppedWork {
    /// Turns of a model that ran, a subagent's too.
    pub turns: usize,
    /// Runs of a coding agent and commands in the background.
    pub runs: usize,
}

impl TurnInput {
    pub(crate) fn is_out(&self) -> bool {
        is_out(&self.remote)
    }
}

impl SessionState {
    /// A turn of `input` begins: its token, and who is behind it.
    pub(super) fn begin(&self, running: &mut MutexGuard<'_, Option<CancellationToken>>, input: &TurnInput) -> CancellationToken {
        let token = CancellationToken::new();
        **running = Some(token.clone());
        *self.behind.lock().unwrap() = Behind { by: input.remote.clone(), revoked: false };
        token
    }

    pub(super) fn started_by(&self) -> Option<RemoteOrigin> {
        self.behind.lock().unwrap().by.clone()
    }

    /// What waits for the running turn; nothing of a device that is out.
    pub(super) fn take_queued(&self) -> Vec<TurnInput> {
        self.pending.lock().unwrap().drain(..).filter(|input| !input.is_out()).collect()
    }

    /// What the end of a turn says when its device was revoked.
    pub(super) fn why_stopped(&self, status: TurnStatus) -> Option<String> {
        (status == TurnStatus::Cancelled && self.behind.lock().unwrap().revoked).then(|| REVOKED.to_string())
    }

    /// Stop the running turn when `pick` names who started it, and take out what they queued. Whether a turn was stopped here.
    fn stop_started_by(&self, pick: Pick<'_>, pausable: bool) -> bool {
        let running = self.running.lock().unwrap();
        self.pending.lock().unwrap().retain(|input| !pick(input.remote.as_ref()));
        let Some(token) = running.as_ref().filter(|t| !t.is_cancelled()) else { return false };
        let mut behind = self.behind.lock().unwrap();
        if !pick(behind.by.as_ref()) {
            return false;
        }
        behind.revoked = true;
        // As the owner's Stop (agent-loop.md H.2a): the work of the conversation is paused.
        if pausable {
            self.owner_stop.store(true, Ordering::Relaxed);
        }
        token.cancel();
        true
    }
}

impl Agent {
    /// Stop what runs now and was started by a device `pick` names: its turns, its subagents and coder runs, its background commands. Work of
    /// others goes on, also when the device wrote into it.
    pub async fn stop_started_by(self: &Arc<Self>, pick: Pick<'_>) -> StoppedWork {
        let mut stopped = StoppedWork { turns: 0, runs: self.stop_children_started_by(pick).await };
        let sessions: Vec<Arc<SessionState>> = self.sessions.lock().unwrap().values().cloned().collect();
        for s in sessions {
            let pausable = super::paused::pausable(&s.meta.lock().await.origin);
            stopped.turns += usize::from(s.stop_started_by(pick, pausable));
        }
        stopped.runs += crate::tools::background::Background::shared().stop_started_by(pick);
        stopped
    }
}
