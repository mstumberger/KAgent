//! The Paired device behind a turn (remote.md section 10.2): kept with the running turn, and the turns of a device that is out are stopped.
//! SECURITY: a revoke ends the stay of the device first and searches then. A turn is started under the lock this search takes, after it asked
//! for the stay; so it does not start, or it is found.
//!
//! A device can also write into work of others (section 9.2): a message into a running turn, an answer to its question, a message to its
//! subagent. The turn stays whose it was, and from then to its end each of its calls has the device behind it: what a phone signs is asked
//! for in every mode. Which call came from which words is not guessed.

use std::future::Future;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};

use tokio_util::sync::CancellationToken;

use super::state::{SessionState, TurnInput};
use super::Agent;
use crate::audit::remote::{self, is_out, Pick, RemoteOrigin, REVOKED};
use crate::permission::{needs_step_up, ApprovalDecision, ApprovalVia};
use crate::protocol::TurnStatus;
use crate::tool::CallAssessment;

/// Why such a call is refused after a revoke.
pub const WROTE_REVOKED: &str = "a phone that wrote into this work was revoked; ask for it again in a new message";

#[derive(Default)]
pub(crate) struct Behind {
    by: Option<RemoteOrigin>,
    /// The devices whose words joined the turn, which others started.
    joined: Vec<RemoteOrigin>,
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

    /// The device whose words it carries.
    fn words_of(&self) -> Option<RemoteOrigin> {
        self.remote.clone().or_else(|| self.words.clone())
    }
}

impl SessionState {
    /// A turn of `input` begins: its token, and who is behind it.
    pub(super) fn begin(&self, running: &mut MutexGuard<'_, Option<CancellationToken>>, input: &TurnInput) -> CancellationToken {
        let token = CancellationToken::new();
        **running = Some(token.clone());
        *self.behind.lock().unwrap() = Behind { by: input.remote.clone(), joined: input.words.iter().cloned().collect(), revoked: false };
        token
    }

    pub(super) fn started_by(&self) -> Option<RemoteOrigin> {
        self.behind.lock().unwrap().by.clone()
    }

    /// What waits for the running turn; nothing of a device that is out.
    pub(super) fn take_queued(&self) -> Vec<TurnInput> {
        let queued: Vec<TurnInput> = self.pending.lock().unwrap().drain(..).filter(|input| !input.is_out()).collect();
        // One that was sent while the turn before this one ran.
        queued.iter().for_each(|input| self.join(input));
        queued
    }

    /// The words of `input` go into the running turn.
    pub(super) fn join(&self, input: &TurnInput) {
        remote::join(&mut self.behind.lock().unwrap().joined, input.words_of());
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
        self.deny_joined(pick);
        stopped.runs += crate::tools::background::Background::shared().stop_started_by(pick);
        stopped
    }

    /// Words of `by` go into what runs in `session_id`: into its turn, and for a subagent into all it does from now on. Nothing runs: nothing.
    pub(crate) fn wrote_into(&self, session_id: &str, by: Option<RemoteOrigin>) {
        if by.is_none() {
            return;
        }
        if self.is_child(session_id) {
            return self.children.wrote(session_id, by);
        }
        let Some(state) = self.sessions.lock().unwrap().get(session_id).cloned() else { return };
        // A turn that begins later has the devices of its own input.
        if state.running.lock().unwrap().is_some() {
            remote::join(&mut state.behind.lock().unwrap().joined, by);
        }
    }

    /// Words of `by` go to the worker `session_id` of a run, which may not have started yet.
    pub(crate) fn wrote_to_worker(&self, session_id: &str, by: RemoteOrigin) {
        self.children.wrote(session_id, Some(by));
    }

    /// A card of the conversation was answered: the text a device put into its answer is read by the model.
    pub fn answered_with_words(&self, session_id: &str, decision: &ApprovalDecision, by: &Option<RemoteOrigin>) {
        if matches!(decision, ApprovalDecision::Answer { .. } | ApprovalDecision::Deny { reason: Some(_) }) {
            self.wrote_into(session_id, by.clone().map(|by| RemoteOrigin { step_up: false, ..by }));
        }
    }

    /// The devices that wrote into what runs in `session_id`: into its running turn, or to this subagent.
    fn joined(&self, session_id: &str) -> Vec<RemoteOrigin> {
        let state = self.sessions.lock().unwrap().get(session_id).cloned();
        // Over with the turn: a call at the machine after it (voice) has nothing to do with them.
        let running = state.filter(|s| s.running.lock().unwrap().is_some());
        let mut all = running.map(|s| s.behind.lock().unwrap().joined.clone()).unwrap_or_default();
        self.children.words(session_id).into_iter().for_each(|by| remote::join(&mut all, Some(by)));
        all
    }

    /// Run the calls of a turn with the device behind them that started it, else the one that wrote into it (section 9.2).
    pub(super) async fn behind_words<F: Future>(&self, session_id: &str, calls: F) -> F::Output {
        let by = remote::current().or_else(|| remote::of_words(&self.joined(session_id)));
        remote::scope(by, calls).await
    }

    /// Why a call a phone signs does not run: a device that started the work or wrote into it is out. Also when the owner said yes at the
    /// window: what asked for it may be its words. `asks`: a rule's card, which is signed too.
    pub(super) fn words_refusal(&self, session_id: &str, a: &CallAssessment, asks: bool) -> Option<String> {
        let signed = asks || a.signed_from_phone() || a.privileged || a.root_action || a.destructive;
        (signed && (is_out(&remote::current()) || self.joined(session_id).iter().any(|by| by.stay.is_over()))).then(|| format!("not done: {WROTE_REVOKED}"))
    }

    /// The cards that wait for a call a phone signs, in work that a device `pick` names wrote into: they are answered with a no.
    fn deny_joined(&self, pick: Pick<'_>) {
        for card in self.broker.pending() {
            if needs_step_up(&card, &ApprovalDecision::AllowOnce) && self.joined(&card.session_id).iter().any(|by| pick(Some(by))) {
                self.broker.resolve(&card.request_id, ApprovalDecision::Deny { reason: Some(WROTE_REVOKED.into()) }, ApprovalVia::Rule);
            }
        }
    }
}
