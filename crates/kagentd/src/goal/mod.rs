//! The goal of a conversation (session-goal.md): the owner's four acts and the driver that starts the next goal turn when the
//! conversation is idle. A goal turn is sent as a task's turn is, so it is unattended work, and every card it raises is denied here.

pub mod http;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_unattended;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use kagent_core::agent::Agent;
use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::goal::{clean_text, Goal, GoalState, DEFAULT_TURNS, MAX_TURNS};
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia};
use kagent_core::protocol::{AgentEvent, TurnStatus, Via};
use kagent_core::session::SessionOrigin;
use serde_json::json;
use tokio::sync::broadcast::{self, error::RecvError};

pub const TURN_LIMIT: &str = "turn limit";
pub const FAILED: &str = "the turn failed";
pub const STOPPED: &str = "stopped";
pub const BY_OWNER: &str = "paused by the owner";
pub const RESTARTED: &str = "the daemon was restarted";
pub const NEEDS_OWNER: &str = "a goal turn runs without the owner: this needs his approval";
/// A walk up from a card's conversation to the goal's is bounded.
const MAX_DEPTH: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NotFound,
    Invalid(&'static str),
    Conflict(&'static str),
    Failed(String),
}

pub const NOT_A_CHAT: &str = "only a conversation that began as a chat can have a goal";
pub const BAD_TEXT: &str = "the goal is 1 to 2000 characters";
pub const BAD_TURNS: &str = "maxTurns is 1 to 50";
pub const HAS_ONE: &str = "this conversation has a goal: remove it first";
pub const NOT_ACTIVE: &str = "this conversation has no active goal";
pub const NOT_PAUSED: &str = "this conversation has no paused goal";
pub const AT_LIMIT: &str = "the goal is at its turn limit: resume with a higher maxTurns";

pub struct Goals {
    agent: Arc<Agent>,
    events: broadcast::Sender<AgentEvent>,
    audit: Option<Arc<AuditLog>>,
    /// Between a completed goal turn and the next.
    pub gap: Duration,
    /// After a restart, before a goal that was idle goes on.
    pub restart_gap: Duration,
    driving: Mutex<HashSet<String>>,
    in_turn: Mutex<HashSet<String>>,
    /// Counted up at every act of the owner on a conversation's goal (set, pause, resume, remove): a goal turn that ends after one
    /// does not put its own end on the goal that is there now.
    acts: Mutex<std::collections::HashMap<String, u64>>,
}

fn turns_ok(max: Option<u32>) -> Result<Option<u32>, Refusal> {
    match max {
        Some(n) if !(1..=MAX_TURNS).contains(&n) => Err(Refusal::Invalid(BAD_TURNS)),
        other => Ok(other),
    }
}

impl Goals {
    pub fn new(agent: Arc<Agent>, events: broadcast::Sender<AgentEvent>, audit: Option<Arc<AuditLog>>) -> Arc<Self> {
        Arc::new(Self { agent, events, audit, gap: Duration::from_secs(2), restart_gap: Duration::from_secs(30), driving: Mutex::default(), in_turn: Mutex::default(), acts: Mutex::default() })
    }

    /// One `change` record: the state and the count, never the goal's text or the model's line.
    fn note(&self, session: &str, what: &str, goal: Option<&Goal>) {
        let fixed = |g: &Goal| g.reason.clone().filter(|_| g.state == GoalState::Paused);
        let line = json!({"goal": what, "state": goal.map(|g| g.state), "turns": goal.map(|g| g.turns), "maxTurns": goal.map(|g| g.max_turns), "reason": goal.and_then(fixed)});
        if let Some(e) = self.audit.as_ref().and_then(|a| a.append(AuditKind::Change, session, line).err()) {
            tracing::warn!(session, "a change of a goal could not be written to the audit log: {e}");
        }
    }

    async fn change(&self, session: &str, change: impl FnOnce(&mut Option<Goal>) -> bool + Send) -> Result<bool, Refusal> {
        let changed = self.agent.change_goal(session, change).await.map_err(|e| Refusal::Failed(format!("{e:#}")))?;
        if changed {
            *self.acts.lock().unwrap().entry(session.to_string()).or_default() += 1;
        }
        Ok(changed)
    }

    fn acts_on(&self, session: &str) -> u64 {
        self.acts.lock().unwrap().get(session).copied().unwrap_or(0)
    }

    async fn now(&self, session: &str) -> Option<Goal> {
        self.agent.goal(session).await.ok().flatten()
    }

    /// The owner sets the goal; the loop starts.
    pub async fn set(self: &Arc<Self>, session: &str, text: &str, max_turns: Option<u32>) -> Result<Goal, Refusal> {
        let meta = self.agent.store().meta(session).await.map_err(|_| Refusal::NotFound)?;
        if meta.origin != SessionOrigin::Chat || meta.parent.is_some() {
            return Err(Refusal::Invalid(NOT_A_CHAT));
        }
        let text = clean_text(text).ok_or(Refusal::Invalid(BAD_TEXT))?;
        let max_turns = turns_ok(max_turns)?.unwrap_or(DEFAULT_TURNS);
        let new = Goal { text, state: GoalState::Active, turns: 0, max_turns, in_turn: false, reason: None, set_at: Utc::now(), ended_at: None };
        let (goal, set_at) = (new.clone(), new.set_at);
        let set = self.change(session, move |at| {
            if at.as_ref().is_some_and(|g| matches!(g.state, GoalState::Active | GoalState::Paused)) {
                return false;
            }
            *at = Some(new);
            true
        });
        if !set.await? {
            return Err(Refusal::Conflict(HAS_ONE));
        }
        // As at his Resume: a Stop of his before this goal must not pause it before its first turn. A goal that cannot start is not
        // left behind as active: it would never run, and a second try would be refused as "has one".
        if let Err(e) = self.agent.clear_stop(session).await {
            let back = self.change(session, move |at| at.as_ref().is_some_and(|g| g.set_at == set_at) && at.take().is_some());
            if let Err(again) = back.await {
                tracing::warn!(session, "a goal that could not start could not be taken back: {again:?}");
            }
            return Err(Refusal::Failed(format!("{e:#}")));
        }
        self.note(session, "set", Some(&goal));
        self.kick(session);
        Ok(goal)
    }

    /// `active` to `paused` with `reason`; a running goal turn is cancelled. Whether it was active.
    pub async fn pause(&self, session: &str, reason: &'static str) -> Result<bool, Refusal> {
        let paused = self.change(session, |at| match at {
            Some(goal) if goal.active() => {
                goal.end(GoalState::Paused, reason, Utc::now());
                true
            }
            _ => false,
        });
        if !paused.await? {
            return Ok(false);
        }
        self.note(session, "pause", self.now(session).await.as_ref());
        self.cancel_turn(session).await;
        Ok(true)
    }

    async fn cancel_turn(&self, session: &str) {
        if self.in_turn.lock().unwrap().contains(session) {
            self.agent.cancel(session).await;
        }
    }

    pub async fn pause_by_owner(&self, session: &str) -> Result<Goal, Refusal> {
        self.agent.store().meta(session).await.map_err(|_| Refusal::NotFound)?;
        if !self.pause(session, BY_OWNER).await? {
            return Err(Refusal::Conflict(NOT_ACTIVE));
        }
        self.now(session).await.ok_or(Refusal::NotFound)
    }

    /// `paused` to `active`, by the owner only; the count is kept.
    pub async fn resume(self: &Arc<Self>, session: &str, max_turns: Option<u32>) -> Result<Goal, Refusal> {
        self.agent.store().meta(session).await.map_err(|_| Refusal::NotFound)?;
        let max_turns = turns_ok(max_turns)?;
        let mut why = NOT_PAUSED;
        let resumed = self.change(session, |at| match at {
            Some(goal) if goal.state == GoalState::Paused => {
                let max = max_turns.unwrap_or(goal.max_turns);
                if goal.turns >= max {
                    why = AT_LIMIT;
                    return false;
                }
                (goal.state, goal.max_turns, goal.reason, goal.ended_at, goal.in_turn) = (GoalState::Active, max, None, None, false);
                true
            }
            _ => false,
        });
        if !resumed.await? {
            return Err(Refusal::Conflict(why));
        }
        // His Stop left a mark under which a turn that is not his does nothing: this is his word that the work goes on. When the mark
        // cannot be taken off the goal is paused again: active and never driven it would only block a second try.
        if let Err(e) = self.agent.clear_stop(session).await {
            if let Err(again) = self.pause(session, FAILED).await {
                tracing::warn!(session, "a goal that could not go on could not be paused again: {again:?}");
            }
            return Err(Refusal::Failed(format!("{e:#}")));
        }
        let goal = self.now(session).await.ok_or(Refusal::NotFound)?;
        self.note(session, "resume", Some(&goal));
        self.kick(session);
        Ok(goal)
    }

    pub async fn remove(&self, session: &str) -> Result<(), Refusal> {
        self.agent.store().meta(session).await.map_err(|_| Refusal::NotFound)?;
        if !self.change(session, |at| at.take().is_some()).await? {
            return Err(Refusal::NotFound);
        }
        self.note(session, "remove", None);
        self.cancel_turn(session).await;
        Ok(())
    }

    /// Stop all: every active goal is paused, also one that waits for its first turn after a restart and is not driven yet.
    pub fn stop_all(self: &Arc<Self>) {
        let mut sessions: Vec<String> = self.driving.lock().unwrap().iter().cloned().collect();
        let this = self.clone();
        tokio::spawn(async move {
            let stored = this.agent.store().list().await.unwrap_or_default();
            sessions.extend(stored.into_iter().filter(|m| m.goal.as_ref().is_some_and(Goal::active)).map(|m| m.id).filter(|id| !sessions.contains(id)).collect::<Vec<_>>());
            for session in sessions {
                if let Err(e) = this.pause(&session, STOPPED).await {
                    tracing::warn!(session, "a goal could not be paused at Stop all: {e:?}");
                }
            }
        });
    }

    /// In the daemon that owns the port: a goal whose turn the restart cut off is paused, one that was idle goes on.
    pub async fn recover(self: &Arc<Self>) {
        for meta in self.agent.store().list().await.unwrap_or_default() {
            let Some(goal) = meta.goal.filter(Goal::active) else { continue };
            if goal.in_turn {
                let cut = self.change(&meta.id, |at| match at {
                    Some(goal) if goal.active() => {
                        goal.in_turn = false;
                        goal.end(GoalState::Paused, RESTARTED, Utc::now());
                        true
                    }
                    _ => false,
                });
                if cut.await.unwrap_or(false) {
                    self.note(&meta.id, "pause", self.now(&meta.id).await.as_ref());
                }
            } else {
                let (this, wait) = (self.clone(), self.restart_gap);
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    this.kick(&meta.id);
                });
            }
        }
    }

    /// Start the driver of this conversation unless it runs.
    pub fn kick(self: &Arc<Self>, session: &str) {
        if !self.driving.lock().unwrap().insert(session.to_string()) {
            return;
        }
        let (this, session) = (self.clone(), session.to_string());
        tokio::spawn(async move {
            this.drive(&session).await;
            this.driving.lock().unwrap().remove(&session);
            // A resume that came while this driver was leaving found it still listed.
            if this.now(&session).await.is_some_and(|g| g.active()) {
                this.kick(&session);
            }
        });
    }

    async fn drive(&self, session: &str) {
        loop {
            if self.agent.is_running(session).await {
                self.agent.wait_idle(session).await;
            }
            // The owner's Stop of any turn of this conversation pauses the goal: after it a turn that is not his does nothing.
            let stopped = self.agent.store().meta(session).await.ok().and_then(|m| m.last_turn).is_some_and(|l| l.paused);
            let mut next = None;
            let step = self.agent.change_goal(session, |at| match at {
                Some(goal) if goal.active() && stopped => {
                    goal.end(GoalState::Paused, STOPPED, Utc::now());
                    true
                }
                Some(goal) if goal.active() && goal.turns >= goal.max_turns => {
                    goal.end(GoalState::Paused, TURN_LIMIT, Utc::now());
                    true
                }
                // Counted and stored before the turn starts: a daemon that dies again and again still ends at the limit.
                Some(goal) if goal.active() => {
                    (goal.turns, goal.in_turn) = (goal.turns + 1, true);
                    next = Some(goal.clone());
                    true
                }
                _ => false,
            });
            let Some(goal) = step.await.ok().and(next) else {
                if let Some(goal) = self.now(session).await.filter(|g| g.state == GoalState::Paused) {
                    self.note(session, "pause", Some(&goal));
                }
                return;
            };
            // What the owner does to the goal from here on is seen at the end of this turn.
            let acts = self.acts_on(session);
            // Listening before the turn starts, so no card of it is missed.
            let cards = self.events.subscribe();
            self.in_turn.lock().unwrap().insert(session.to_string());
            // Nobody attends this turn: whatever the permission mode is, its calls are judged as in `ask`, and the card is denied below.
            self.agent.permissions().set_unattended(session, true);
            let started = self.agent.send_idle(session, kagent_core::goal::turn_text(&goal), Via::Task).await;
            // `None`: the owner's own turn got there first, so this one did not start.
            let status = match started {
                Ok(Some((_, handle))) => {
                    self.cancel_unwanted(session, acts).await;
                    Some(self.watch(session, handle, cards).await)
                }
                Ok(None) => None,
                Err(e) => {
                    tracing::warn!(session, "a goal turn could not start: {e:#}");
                    Some(TurnStatus::Failed)
                }
            };
            self.agent.permissions().set_unattended(session, false);
            self.in_turn.lock().unwrap().remove(session);
            let after = self.agent.change_goal(session, |at| {
                let Some(goal) = at else { return false };
                goal.in_turn = false;
                // The owner removed, set, paused or resumed meanwhile: the goal that is there now is not the one this turn ran for, or
                // has his newer word. The end of this turn is not put on it.
                if self.acts_on(session) != acts {
                    return true;
                }
                match status {
                    None => goal.turns = goal.turns.saturating_sub(1),
                    Some(TurnStatus::Failed) if goal.active() => goal.end(GoalState::Paused, FAILED, Utc::now()),
                    Some(TurnStatus::Cancelled) if goal.active() => goal.end(GoalState::Paused, STOPPED, Utc::now()),
                    _ => {}
                }
                true
            });
            if let Err(e) = after.await {
                tracing::warn!(session, "the end of a goal turn could not be stored, the goal stops here: {e:#}");
                return;
            }
            match self.now(session).await {
                Some(goal) if goal.active() && status.is_some() => tokio::time::sleep(self.gap).await,
                Some(goal) if goal.active() => {}
                Some(goal) => {
                    self.note(session, "end", Some(&goal));
                    return;
                }
                None => return,
            }
        }
    }

    /// The goal turn has started. A Pause, a Remove or Stop all that came after the turn was counted and before it ran found no turn
    /// to cancel: the goal is read again, and the turn is cancelled when the goal is not the active one it was started for.
    async fn cancel_unwanted(&self, session: &str, acts: u64) {
        if self.acts_on(session) != acts || !self.now(session).await.is_some_and(|g| g.active()) {
            self.agent.cancel(session).await;
        }
    }

    /// Until the goal turn ends: every card of the goal turn, or of a conversation it started, is denied at once.
    async fn watch(&self, session: &str, handle: kagent_core::agent::TurnHandle, mut cards: broadcast::Receiver<AgentEvent>) -> TurnStatus {
        let mut end = Box::pin(handle.wait());
        loop {
            tokio::select! {
                result = &mut end => {
                    self.deny_waiting(session);
                    return result.status;
                }
                event = cards.recv() => match event {
                    Ok(AgentEvent::ApprovalRequested(card)) => self.deny(session, &card),
                    Err(RecvError::Lagged(_)) => self.deny_waiting(session),
                    Ok(_) => {}
                    Err(RecvError::Closed) => return end.await.status,
                },
            }
        }
    }

    fn deny_waiting(&self, session: &str) {
        for card in self.agent.broker().pending() {
            self.deny(session, &card);
        }
    }

    /// Only a card of work nobody attends: the goal turn's own, or one of a conversation that such a turn started. A card of a child
    /// the owner's own turn started waits for him, also while a goal turn runs.
    fn deny(&self, session: &str, card: &ApprovalRequest) {
        if !self.agent.permissions().is_unattended(&card.session_id) {
            return;
        }
        let mut at = card.session_id.clone();
        for _ in 0..MAX_DEPTH {
            if at == session {
                self.agent.broker().resolve(&card.request_id, ApprovalDecision::Deny { reason: Some(NEEDS_OWNER.to_string()) }, ApprovalVia::Rule);
                return;
            }
            match self.agent.parent_of(&at) {
                Some(parent) => at = parent,
                None => return,
            }
        }
    }
}
