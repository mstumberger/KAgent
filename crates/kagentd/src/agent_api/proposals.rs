//! The proposals of the outside agents (agent-integration.md section 5): what was asked, exactly, and where the owner's answer stands.
//! Memory only: a restart forgets them (a card does not survive a restart either).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// How long a proposal can be answered and applied.
pub const TTL: Duration = Duration::from_secs(15 * 60);
pub const MAX_OPEN: usize = 5;
pub const MAX_CALLS: usize = 5;
pub const MAX_REASON: usize = 300;
/// A finished proposal is kept this long for the window and for a late `apply`.
const KEEP: i64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The card waits for the owner.
    PendingApproval,
    /// The owner said yes; nothing has run.
    Approved,
    Denied,
    Expired,
    /// The token was revoked.
    Cancelled,
    Applying,
    Applied,
    Failed,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::PendingApproval => "pending_approval",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
            Self::Applying => "applying",
            Self::Applied => "applied",
            Self::Failed => "failed",
        }
    }

    /// Counts against the open proposals of a token.
    pub fn open(self) -> bool {
        matches!(self, Self::PendingApproval | Self::Approved | Self::Applying)
    }
}

/// One call of a proposal, as it will run.
#[derive(Debug, Clone)]
pub struct PCall {
    pub id: String,
    pub tool: String,
    pub input: Value,
    pub summary: String,
    pub risk: kagent_core::tool::Risk,
    pub destructive: bool,
    pub privileged: bool,
    /// It widens what the agent may do: a phone's yes to its card is signed (remote.md section 9.2).
    pub widens: bool,
    pub preview: Option<String>,
    /// Why this call asks every time (`full_asks`: an install, text that cannot be read first), as the chat's card says it.
    pub asks: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CallResult {
    pub tool: String,
    pub status: String,
    pub output: String,
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: String,
    pub token_id: String,
    pub token_name: String,
    /// The agent's words, cleaned: untrusted.
    pub reason: String,
    pub calls: Vec<PCall>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub state: State,
    /// How the owner answered: click, voice, telegram, timeout...
    pub via: Option<String>,
    pub results: Vec<CallResult>,
    pub change_ids: Vec<String>,
    /// The card of the broker.
    pub request_id: String,
    pub cancel: CancellationToken,
}

pub struct Proposals {
    map: Mutex<HashMap<String, Proposal>>,
    ttl_ms: AtomicU64,
}

impl Default for Proposals {
    fn default() -> Self {
        Self { map: Default::default(), ttl_ms: AtomicU64::new(TTL.as_millis() as u64) }
    }
}

impl Proposals {
    pub fn ttl(&self) -> Duration {
        Duration::from_millis(self.ttl_ms.load(Ordering::Relaxed))
    }

    pub fn set_ttl(&self, ttl: Duration) {
        self.ttl_ms.store(ttl.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn insert(&self, p: Proposal) {
        let mut map = self.map.lock().unwrap();
        let cutoff = Utc::now() - chrono::Duration::seconds(KEEP);
        map.retain(|_, q| q.state.open() || q.expires_at > cutoff);
        map.insert(p.id.clone(), p);
    }

    /// The proposal `id` of this token (another token's is not found).
    pub fn get_for(&self, id: &str, token_id: &str) -> Option<Proposal> {
        self.map.lock().unwrap().get(id).filter(|p| p.token_id == token_id).cloned()
    }

    pub fn open_of(&self, token_id: &str) -> usize {
        self.map.lock().unwrap().values().filter(|p| p.token_id == token_id && p.state.open()).count()
    }

    /// Move `id` to `to` if it is in one of `from`: whether it moved.
    pub fn transition(&self, id: &str, from: &[State], to: State, via: Option<&str>) -> bool {
        let mut map = self.map.lock().unwrap();
        let Some(p) = map.get_mut(id).filter(|p| from.contains(&p.state)) else { return false };
        p.state = to;
        if let Some(v) = via {
            p.via = Some(v.to_string());
        }
        true
    }

    /// The outcome of an apply: the results and the changes it made.
    pub fn finish(&self, id: &str, state: State, results: Vec<CallResult>, change_ids: Vec<String>) {
        if let Some(p) = self.map.lock().unwrap().get_mut(id) {
            p.state = state;
            p.results = results;
            p.change_ids = change_ids;
        }
    }

    /// Every proposal that is still open and past its time becomes `expired`, and its card is withdrawn. The ids that moved.
    pub fn expire_due(&self, now: DateTime<Utc>) -> Vec<String> {
        let mut moved = Vec::new();
        for p in self.map.lock().unwrap().values_mut() {
            if matches!(p.state, State::PendingApproval | State::Approved) && p.expires_at <= now {
                p.state = State::Expired;
                p.cancel.cancel();
                moved.push(p.id.clone());
            }
        }
        moved
    }

    /// A revoked token: its open proposals are cancelled and their cards withdrawn.
    pub fn cancel_token(&self, token_id: &str) {
        for p in self.map.lock().unwrap().values_mut() {
            if p.token_id == token_id && matches!(p.state, State::PendingApproval | State::Approved) {
                p.state = State::Cancelled;
                p.cancel.cancel();
            }
        }
    }

    /// For Settings -> Agents: what waits and what finished lately, newest first. Plain text for the owner's screen.
    pub fn view(&self) -> Vec<Value> {
        let mut all: Vec<Proposal> = self.map.lock().unwrap().values().cloned().collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        all.iter()
            .take(30)
            .map(|p| {
                json!({
                    "id": p.id, "tokenId": p.token_id, "token": p.token_name, "reason": p.reason, "state": p.state.word(), "via": p.via,
                    "createdAt": p.created_at, "expiresAt": p.expires_at, "requestId": p.request_id,
                    "calls": p.calls.iter().map(|c| json!({"tool": c.tool, "summary": c.summary, "risk": c.risk, "input": c.input})).collect::<Vec<_>>(),
                })
            })
            .collect()
    }
}
