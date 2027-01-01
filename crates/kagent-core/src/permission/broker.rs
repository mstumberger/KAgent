//! The broker: approval cards, who answered and the pending waits (moved from permission.rs).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

use crate::audit::remote::{self, RemoteOrigin};
use crate::protocol::AgentEvent;
use crate::remote::step_up::{self, StepUpProof};
use crate::tool::Risk;

use super::root;

/// What a card is about: a tool call, a plan to approve (plan mode, `plan_exit`), a
/// question to the owner (`ask_owner`, tools.md section 19b), or a model request over the
/// spend guard's ask line (spend.md section 3.1: Send, Summarize first, Cancel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalKind {
    #[default]
    Tool,
    Plan,
    Question,
    Spend,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub request_id: String,
    pub session_id: String,
    pub call_id: String,
    pub tool: String,
    /// A tool call, or a plan to approve; a card from before S24 is a tool call.
    #[serde(default)]
    pub kind: ApprovalKind,
    pub input: Value,
    pub summary: String,
    pub reason: String,
    pub risk: Risk,
    pub privileged: bool,
    /// Potentially destructive: voice confirmation needs an explicit phrase.
    #[serde(default)]
    pub destructive: bool,
    /// Whether "always allow" may be offered (not for always-ask/privileged calls).
    pub can_remember: bool,
    pub rule_key: String,
    /// Dry-run output from `Tool::preview` (apt simulation, diff, old -> new value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// An outside agent asks (agent-integration.md section 5): its token's name and its own words. Every surface says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentAsk>,
    /// An update, upgrade or root shell command (priv-ops.md section 8), or a change of the network guard asked from voice
    /// (network-guard.md section 13.4; `privileged` is false then): never rememberable, allowed only by a click, or by voice
    /// when `voice_ok`.
    #[serde(default)]
    pub root_action: bool,
    /// A root action or a rule's card the owner may confirm by his spoken yes: mode `full`, asked from voice (the owner's decision
    /// of 2026-12-16; the broker checks the mode again at the answer, `resolve_spoken`).
    #[serde(default)]
    pub voice_ok: bool,
    /// A card a project's rule raised (routes.md section 12.12.2): allowed by the owner's click, never by Telegram or a stored
    /// rule, by voice only when `voice_ok` and the mode is still `full`; a no from anywhere denies it.
    #[serde(default)]
    pub click_only: bool,
    /// The call widens what the agent is told or may do (`CallAssessment::signed_from_phone`): a phone's yes needs a Step-up (remote.md
    /// section 9.2 A). For the window it changes nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub widens: bool,
}

/// Who asks on a card of an outside agent. `reason` is the agent's own text: untrusted, shown as its claim, never as markdown or links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAsk {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub token_id: String,
    #[serde(default)]
    pub proposal_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "camelCase")]
pub enum ApprovalDecision {
    AllowOnce,
    AllowSession,
    AllowAlways,
    Deny {
        #[serde(default)]
        reason: Option<String>,
    },
    /// The answer of a question card (`ask_owner`, tools.md section 19b): what the owner
    /// picked, `{"<question>": "<label>" | ["<label>", ...]}`. The tool renders it as its
    /// result, so the model goes on with the answer.
    Answer {
        answer: Value,
    },
}

impl ApprovalDecision {
    pub fn label(&self) -> &'static str {
        match self {
            Self::AllowOnce => "allowOnce",
            Self::AllowSession => "allowSession",
            Self::AllowAlways => "allowAlways",
            Self::Deny { .. } => "deny",
            Self::Answer { .. } => "answer",
        }
    }
}

/// How a card was answered: the `via` of its audit record (config.md section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalVia {
    /// The web UI or the API.
    Click,
    Voice,
    Telegram,
    /// A policy answered it, not a person (a task's `onApproval: deny`).
    Rule,
    /// Nobody answered within the approval timeout.
    Timeout,
    /// The turn was cancelled while the card waited.
    Cancel,
}

impl ApprovalVia {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Voice => "voice",
            Self::Telegram => "telegram",
            Self::Rule => "rule",
            Self::Timeout => "timeout",
            Self::Cancel => "cancel",
        }
    }
}

/// The answer of a card: the decision, how it came, and the Paired device it came from (`None`: the machine itself).
pub type Answered = (ApprovalDecision, ApprovalVia, Option<RemoteOrigin>);

type Pending = HashMap<String, (ApprovalRequest, oneshot::Sender<Answered>, std::time::Instant)>;

/// Whether `decision` on this card, sent from a Paired device, needs a Step-up (remote.md section 9.2 A). An `answer` allows a tool
/// call as `allowOnce` does (`agent/calls.rs`), so it is judged by the card too.
pub fn needs_step_up(request: &ApprovalRequest, decision: &ApprovalDecision) -> bool {
    match decision {
        ApprovalDecision::Deny { .. } => false,
        ApprovalDecision::AllowAlways => true,
        ApprovalDecision::AllowOnce | ApprovalDecision::AllowSession | ApprovalDecision::Answer { .. } => request.privileged || request.root_action || request.destructive || request.widens || request.click_only,
    }
}

/// The tools whose cards are allowed at the machine only, by a click: no spoken yes, no phone, not Telegram.
const AT_THE_MACHINE_ONLY: [&str; 2] = ["security_check", "secret_run"];

/// Holds pending approvals. The UI answers through `resolve`; a cancelled turn or a
/// timeout resolves the wait as a denial so the loop can always finish.
pub struct PermissionBroker {
    pending: Mutex<Pending>,
    events: broadcast::Sender<AgentEvent>,
    timeout: Duration,
}

impl PermissionBroker {
    pub fn new(events: broadcast::Sender<AgentEvent>, timeout: Duration) -> Arc<Self> {
        Arc::new(Self { pending: Mutex::new(HashMap::new()), events, timeout })
    }

    /// The waiting cards, oldest first.
    pub fn pending(&self) -> Vec<ApprovalRequest> {
        self.pending_timed().into_iter().map(|(r, _)| r).collect()
    }

    /// The waiting cards with when each went up, oldest first (a spoken yes answers the one said last, voice.md section 12).
    pub fn pending_timed(&self) -> Vec<(ApprovalRequest, std::time::Instant)> {
        let mut all: Vec<_> = self.pending.lock().unwrap().values().map(|(r, _, at)| (r.clone(), *at)).collect();
        all.sort_by_key(|(_, at)| *at);
        all
    }

    pub async fn request(&self, request: ApprovalRequest, cancel: &CancellationToken) -> ApprovalDecision {
        self.request_via(request, cancel).await.0
    }

    /// `request`, and how the card was answered.
    pub async fn request_via(&self, request: ApprovalRequest, cancel: &CancellationToken) -> (ApprovalDecision, ApprovalVia) {
        let (decision, via, _) = self.request_answered(request, cancel).await;
        (decision, via)
    }

    /// `request_via`, and the Paired device that answered (for the audit record).
    pub async fn request_answered(&self, mut request: ApprovalRequest, cancel: &CancellationToken) -> Answered {
        // Marked on the card itself, so that voice says it is answered on the screen (security-checks.md section 10).
        if AT_THE_MACHINE_ONLY.contains(&request.tool.as_str()) {
            (request.click_only, request.voice_ok) = (true, false);
        }
        let (tx, rx) = oneshot::channel();
        let id = request.request_id.clone();
        self.pending.lock().unwrap().insert(id.clone(), (request.clone(), tx, std::time::Instant::now()));
        let _ = self.events.send(AgentEvent::ApprovalRequested(request));
        let (decision, via, by) = tokio::select! {
            r = rx => r.unwrap_or((ApprovalDecision::Deny { reason: Some("approval channel closed".into()) }, ApprovalVia::Cancel, None)),
            _ = cancel.cancelled() => (ApprovalDecision::Deny { reason: Some("turn cancelled".into()) }, ApprovalVia::Cancel, None),
            _ = tokio::time::sleep(self.timeout) => (ApprovalDecision::Deny { reason: Some("approval timed out".into()) }, ApprovalVia::Timeout, None),
        };
        self.pending.lock().unwrap().remove(&id);
        let _ = self.events.send(AgentEvent::ApprovalResolved {
            request_id: id,
            decision: decision.label().into(),
        });
        (decision, via, by)
    }

    /// Whether this answer from a Paired device needs a Step-up; false for a card that is not waiting.
    pub fn step_up_needed(&self, request_id: &str, decision: &ApprovalDecision) -> bool {
        self.pending.lock().unwrap().get(request_id).is_some_and(|(r, _, _)| needs_step_up(r, decision))
    }

    /// Answer a card, saying how (`via`). Returns false when the request is unknown
    /// (already resolved or expired).
    pub fn resolve(&self, request_id: &str, decision: ApprovalDecision, via: ApprovalVia) -> bool {
        self.resolve_with(request_id, decision, via, None, false, None)
    }

    /// The click of a Paired device that came with a checked Step-up (remote.md section 9.4). The proof allows this card only as it waits
    /// now, with this decision; for a card that needs none it changes nothing.
    pub fn resolve_proven(&self, request_id: &str, decision: ApprovalDecision, proof: Option<&StepUpProof>) -> bool {
        self.resolve_with(request_id, decision, ApprovalVia::Click, proof, false, None)
    }

    /// What the card that waits under this id shows now, as the text whose hash a Step-up signs; `None`: none waits.
    pub fn content(&self, request_id: &str) -> Option<String> {
        self.pending.lock().unwrap().get(request_id).and_then(|(r, _, _)| step_up::content(r))
    }

    /// Whether the card under this id is allowed at the machine only: no phone and not Telegram, with a Step-up too.
    pub fn at_the_machine_only(&self, request_id: &str) -> bool {
        self.tool_of(request_id).is_some_and(|t| AT_THE_MACHINE_ONLY.contains(&t.as_str()))
    }

    /// The tool of the card that waits under this id.
    pub fn tool_of(&self, request_id: &str) -> Option<String> {
        self.pending.lock().unwrap().get(request_id).map(|(r, _, _)| r.tool.clone())
    }

    /// Answer a card with the owner's own spoken words. `full`: the permission mode is `full` at this moment (the daemon reads
    /// it when his words arrive): only then does his yes allow a root card or a rule's card marked `voiceOk` (voice.md section 12,
    /// the owner's decision of 2026-12-16), so a switch out of `full` counts at once.
    pub fn resolve_spoken(&self, request_id: &str, decision: ApprovalDecision, full: bool) -> bool {
        self.resolve_with(request_id, decision, ApprovalVia::Voice, None, full, None)
    }

    /// `resolve_spoken` for a card whose spoken question ended at `asked_end` (its card went up before the question was said): the
    /// root card's 30 s count from the end of the question, never from before the card (voice.md section 12, the review of 2026-12-17).
    pub fn resolve_spoken_since(&self, request_id: &str, decision: ApprovalDecision, full: bool, asked_end: std::time::Instant) -> bool {
        self.resolve_with(request_id, decision, ApprovalVia::Voice, None, full, Some(asked_end))
    }

    fn resolve_with(&self, request_id: &str, decision: ApprovalDecision, via: ApprovalVia, proof: Option<&StepUpProof>, full_voice: bool, asked_end: Option<std::time::Instant>) -> bool {
        let mut by = remote::current();
        let mut pending = self.pending.lock().unwrap();
        // Refused here and not only in the route, so no handler can allow such a card for a phone (remote.md section 9.4). The card is
        // compared with the proof under the lock it is answered under: it cannot be another one in between.
        if let Some(phone) = &mut by {
            // A no is always taken: a turn that is stopped with its phone denies its own cards.
            if phone.stay.is_over() && !matches!(decision, ApprovalDecision::Deny { .. }) {
                return false;
            }
            if let Some((card, _, _)) = pending.get(request_id).filter(|(r, _, _)| needs_step_up(r, &decision)) {
                if !proof.is_some_and(|p| p.covers(phone, card, &decision)) {
                    return false;
                }
                phone.step_up = true;
            }
        }
        // security-checks.md section 10: a yes to these comes from the machine. A no is taken from anywhere.
        let away = by.is_some() || via == ApprovalVia::Telegram;
        if away && !matches!(decision, ApprovalDecision::Deny { .. }) && pending.get(request_id).is_some_and(|(r, _, _)| AT_THE_MACHINE_ONLY.contains(&r.tool.as_str())) {
            return false;
        }
        // A root action is allowed only by the owner's click, or by his voice where the card says so (priv-ops.md section 8).
        if let Some((request, _, at)) = pending.get(request_id) {
            let age = root::window_age(*at, asked_end, std::time::Instant::now());
            if !root::may_allow(request, &decision, via, age, pending.values().filter(|(r, _, _)| r.root_action).count(), full_voice) {
                return false;
            }
        }
        match pending.remove(request_id) {
            Some((_, tx, _)) => tx.send((decision, via, by)).is_ok(),
            None => false,
        }
    }
}
