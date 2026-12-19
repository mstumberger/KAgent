//! Permission engine (static decision) and broker (asks a human, awaits the answer).
//!
//! Port of ZCode `core/src/permission/{service,broker}.ts` with fewer modes:
//! `read-only` denies anything mutating, `ask` asks for approval-gated calls, `trusted`
//! auto-allows unprivileged side effects. `always_ask` / privileged calls ask in every
//! mode and can never be satisfied by a stored rule.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

use crate::protocol::AgentEvent;
use crate::tool::{CallAssessment, Risk};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    ReadOnly,
    #[default]
    Ask,
    Trusted,
    /// Full control: every unprivileged action runs without a card, including tools that
    /// normally always ask (terminal send, messages, reboot, browser eval). Root
    /// (privileged) actions still ask. Per-tool `deny`/`ask` overrides still apply.
    Full,
}

/// The reason of a decision the allow list made, before the entry's id.
pub const LISTED_REASON: &str = "matched the allowed command ";

/// "Always allow" rule: tool name + prefix of the call's rule key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowRule {
    pub tool: String,
    pub prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow { reason: String },
    Deny { reason: String },
    Ask { reason: String },
}

/// Per-tool override from settings (`toolOverrides`), applied on top of the mode.
/// It can make a tool stricter (`ask`, `deny`) or looser (`allow`), but `allow` never
/// relaxes privileged or always-ask calls, and read-only mode still wins over `allow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolOverride {
    Allow,
    Ask,
    Deny,
}

impl ToolOverride {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "allow" => Some(Self::Allow),
            "ask" => Some(Self::Ask),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

pub struct PermissionEngine {
    overrides: RwLock<std::collections::HashMap<String, ToolOverride>>,
    mode: RwLock<PermissionMode>,
    rules: RwLock<Vec<AllowRule>>,
    /// "Allow for this session" rules per session id: memory only, gone when the daemon
    /// stops, and never seen from another session.
    session_rules: RwLock<HashMap<String, Vec<AllowRule>>>,
    /// The sessions in plan mode (plan-todo.md section 2): memory only. The agent sets it
    /// with the session's meta, as it does the session rules; the plan step of `evaluate`
    /// reads it, so no mode, rule or override gets past it.
    planning: RwLock<HashSet<String>>,
    /// The allow list of commands of the shell tool (allow-list.md): set by the daemon from its store.
    allow: crate::allowlist::AllowListState,
}

impl PermissionEngine {
    pub fn new(mode: PermissionMode, rules: Vec<AllowRule>) -> Self {
        Self {
            overrides: RwLock::new(Default::default()),
            mode: RwLock::new(mode),
            rules: RwLock::new(rules),
            session_rules: RwLock::new(HashMap::new()),
            planning: RwLock::new(HashSet::new()),
            allow: Default::default(),
        }
    }

    /// The allow list of commands (allow-list.md).
    pub fn allow_list(&self) -> &crate::allowlist::AllowListState {
        &self.allow
    }

    pub fn mode(&self) -> PermissionMode {
        *self.mode.read().unwrap()
    }
    pub fn set_mode(&self, mode: PermissionMode) {
        *self.mode.write().unwrap() = mode;
    }
    pub fn rules(&self) -> Vec<AllowRule> {
        self.rules.read().unwrap().clone()
    }
    pub fn set_rules(&self, rules: Vec<AllowRule>) {
        *self.rules.write().unwrap() = rules;
    }
    pub fn add_rule(&self, rule: AllowRule) {
        let mut rules = self.rules.write().unwrap();
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    /// Remember an allowance for the rest of this daemon run, in `session_id` only.
    pub fn add_session_rule(&self, session_id: &str, rule: AllowRule) {
        let mut rules = self.session_rules.write().unwrap();
        let list = rules.entry(session_id.to_string()).or_default();
        if !list.contains(&rule) {
            list.push(rule);
        }
    }

    /// Whether an allowance of this conversation covers the call.
    fn session_covers(&self, session_id: &str, tool: &str, call: &CallAssessment) -> bool {
        !session_id.is_empty() && self.session_rules.read().unwrap().get(session_id).is_some_and(|rules| rules.iter().any(|r| r.tool == tool && call.rule_key.starts_with(&r.prefix)))
    }

    /// Put `session_id` in or out of plan mode for `evaluate`: the agent does this with
    /// the session's `planning` flag.
    pub fn set_planning(&self, session_id: &str, planning: bool) {
        let mut set = self.planning.write().unwrap();
        if planning {
            set.insert(session_id.to_string());
        } else {
            set.remove(session_id);
        }
    }

    pub fn is_planning(&self, session_id: &str) -> bool {
        self.planning.read().unwrap().contains(session_id)
    }

    pub fn set_overrides(&self, overrides: std::collections::HashMap<String, ToolOverride>) {
        *self.overrides.write().unwrap() = overrides;
    }

    /// The decision for a call made in `session_id` (session allowances are looked up
    /// there and nowhere else), as a call of the chat.
    pub fn evaluate(&self, session_id: &str, tool: &str, call: &CallAssessment) -> Decision {
        self.evaluate_from(session_id, tool, call, Origin::Chat)
    }

    /// `evaluate` for a call of this origin. A call from voice that is `always_ask` asks in
    /// every mode, `full` included (voice-control.md section 4): `full` lets those through
    /// in chat only.
    pub fn evaluate_from(&self, session_id: &str, tool: &str, call: &CallAssessment, origin: Origin) -> Decision {
        self.evaluate_listed(session_id, tool, call, origin, None)
    }

    /// `evaluate_from` for a shell call that matched the entry `listed` of the allow list (allow-list.md section 1): the
    /// match turns an "ask" into "allow" after the deny override, read-only mode, plan mode, destructive and an outside
    /// agent, and never for a privileged, root or always-ask call, nor from Telegram or an outside agent.
    pub fn evaluate_listed(&self, session_id: &str, tool: &str, call: &CallAssessment, origin: Origin, listed: Option<&str>) -> Decision {
        let ovr = self.overrides.read().unwrap().get(tool).copied();
        if ovr == Some(ToolOverride::Deny) {
            return Decision::Deny { reason: format!("'{tool}' is set to deny in tool overrides") };
        }
        // A program that is not KAgent's never runs from voice, Telegram or an outside agent without asking, read-only or not.
        if call.remote_asks && (origin.is_remote() || origin == Origin::Agent) {
            return Decision::Ask { reason: "this tool is a program of another maker: from here it always asks".into() };
        }
        if call.read_only && !call.privileged {
            if ovr == Some(ToolOverride::Ask) {
                return Decision::Ask { reason: format!("'{tool}' is set to always ask") };
            }
            return Decision::Allow { reason: "read-only call".into() };
        }
        let mode = self.mode();
        if mode == PermissionMode::ReadOnly {
            return Decision::Deny {
                reason: "KAgent is in read-only mode; switch the permission mode to run this".into(),
            };
        }
        // Plan mode (plan-todo.md section 2): before anything that could allow the call.
        if let Some(reason) = crate::plan::plan_denial(self.is_planning(session_id), tool, call) {
            return Decision::Deny { reason: reason.into() };
        }
        // Asked in every mode, `full` included, before an override `allow` and any remembered rule; a plain card (coders.md section 7.3).
        // Before the destructive check, so the card names what asks every time (an install, tools.md section 5) and no step that
        // relaxes a destructive call (full-control.md section 2.1) can take it (security review 1 of #309).
        if call.full_asks {
            let mut reason = call.ask_reason.clone().unwrap_or_else(|| "this coder run asks every time: a resume of a conversation KAgent did not start or cannot place, or a run in your own checkout".into());
            if call.destructive {
                reason.push_str("; also potentially destructive");
            }
            return Decision::Ask { reason };
        }
        // Destructive: asks in every mode (full control too), before overrides and rules.
        if call.destructive {
            // A root shell command says so on its card: "runs as ROOT and looks destructive: <reason>".
            let reason = call.ask_reason.clone().filter(|_| call.root_action).unwrap_or_else(|| "potentially destructive: needs your explicit confirmation".into());
            return Decision::Ask { reason };
        }
        // An outside agent's call asks in every mode: before `full`, before an override `allow` and before any
        // remembered rule (a rule of the owner's was made for the owner's own chat).
        if origin == Origin::Agent {
            return Decision::Ask { reason: "a call from an outside agent (MCP) always asks".into() };
        }
        let voice_asks = origin.is_remote() && call.always_ask;
        // A call that asks the first time asks every time from voice, whatever was allowed in the chat. One that only reads
        // (`research`) asks once by voice: this conversation's allowance covers the later ones (never a remembered rule, never Telegram).
        let covered = origin == Origin::Voice && call.research && self.session_covers(session_id, tool, call);
        if origin.is_remote() && call.ask_first && !call.always_ask && !covered {
            return Decision::Ask { reason: if origin == Origin::Telegram { "from Telegram this call always asks" } else { "from voice this call always asks" }.into() };
        }
        if let Some(id) = listed.filter(|_| tool == "shell" && matches!(origin, Origin::Chat | Origin::Voice)) {
            if !call.privileged && !call.root_action && !call.always_ask && !call.destructive && ovr != Some(ToolOverride::Ask) {
                return Decision::Allow { reason: format!("{LISTED_REASON}{id}") };
            }
        }
        if mode == PermissionMode::Full && !call.privileged && ovr != Some(ToolOverride::Ask) && !voice_asks {
            return Decision::Allow { reason: "full control".into() };
        }
        if call.always_ask || call.privileged {
            return Decision::Ask {
                reason: if call.privileged {
                    call.ask_reason.clone().unwrap_or_else(|| "privileged (root) action".into())
                } else {
                    "this tool always asks".into()
                },
            };
        }
        match ovr {
            Some(ToolOverride::Ask) => return Decision::Ask { reason: format!("'{tool}' is set to always ask") },
            Some(ToolOverride::Allow) => return Decision::Allow { reason: format!("'{tool}' is set to allow") },
            _ => {}
        }
        // A remembered rule of the shell tool allows nothing since the allow list (allow-list.md section 7).
        let matched = self.rules.read().unwrap().iter().any(|r| r.tool == tool && tool != "shell" && call.rule_key.starts_with(&r.prefix))
            || (!session_id.is_empty()
                && self
                    .session_rules
                    .read()
                    .unwrap()
                    .get(session_id)
                    .is_some_and(|rules| rules.iter().any(|r| r.tool == tool && call.rule_key.starts_with(&r.prefix))));
        if matched {
            return Decision::Allow { reason: "matched an always-allow rule".into() };
        }
        if call.ask_first && mode != PermissionMode::Full {
            return Decision::Ask { reason: "asks the first time in a conversation".into() };
        }
        if mode == PermissionMode::Trusted {
            return Decision::Allow { reason: "trusted mode".into() };
        }
        if call.needs_approval {
            Decision::Ask { reason: "changes system state".into() }
        } else {
            Decision::Allow { reason: "no approval needed".into() }
        }
    }
}

mod origin;
pub use origin::{Origin, AGENT_SUMMARY_PREFIX};
pub mod voice_work;

/// The confinement of a destructive call to its conversation's project folder, the extra
/// allowance of full control (full-control.md section 2.1).
pub mod full;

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

type Pending = HashMap<String, (ApprovalRequest, oneshot::Sender<(ApprovalDecision, ApprovalVia)>, std::time::Instant)>;

pub mod root;
pub use root::{is_guard, root_confirmation, RootConfirm, GUARD_TOOLS, ROOT_VOICE_WINDOW};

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
        let (tx, rx) = oneshot::channel();
        let id = request.request_id.clone();
        self.pending.lock().unwrap().insert(id.clone(), (request.clone(), tx, std::time::Instant::now()));
        let _ = self.events.send(AgentEvent::ApprovalRequested(request));
        let (decision, via) = tokio::select! {
            r = rx => r.unwrap_or((ApprovalDecision::Deny { reason: Some("approval channel closed".into()) }, ApprovalVia::Cancel)),
            _ = cancel.cancelled() => (ApprovalDecision::Deny { reason: Some("turn cancelled".into()) }, ApprovalVia::Cancel),
            _ = tokio::time::sleep(self.timeout) => (ApprovalDecision::Deny { reason: Some("approval timed out".into()) }, ApprovalVia::Timeout),
        };
        self.pending.lock().unwrap().remove(&id);
        let _ = self.events.send(AgentEvent::ApprovalResolved {
            request_id: id,
            decision: decision.label().into(),
        });
        (decision, via)
    }

    /// Answer a card, saying how (`via`). Returns false when the request is unknown
    /// (already resolved or expired).
    pub fn resolve(&self, request_id: &str, decision: ApprovalDecision, via: ApprovalVia) -> bool {
        self.resolve_with(request_id, decision, via, false, None)
    }

    /// Answer a card with the owner's own spoken words. `full`: the permission mode is `full` at this moment (the daemon reads
    /// it when his words arrive): only then does his yes allow a root card or a rule's card marked `voiceOk` (voice.md section 12,
    /// the owner's decision of 2026-12-16), so a switch out of `full` counts at once.
    pub fn resolve_spoken(&self, request_id: &str, decision: ApprovalDecision, full: bool) -> bool {
        self.resolve_with(request_id, decision, ApprovalVia::Voice, full, None)
    }

    /// `resolve_spoken` for a card whose spoken question ended at `asked_end` (its card went up before the question was said): the
    /// root card's 30 s count from the end of the question, never from before the card (voice.md section 12, the review of 2026-12-17).
    pub fn resolve_spoken_since(&self, request_id: &str, decision: ApprovalDecision, full: bool, asked_end: std::time::Instant) -> bool {
        self.resolve_with(request_id, decision, ApprovalVia::Voice, full, Some(asked_end))
    }

    fn resolve_with(&self, request_id: &str, decision: ApprovalDecision, via: ApprovalVia, full_voice: bool, asked_end: Option<std::time::Instant>) -> bool {
        let mut pending = self.pending.lock().unwrap();
        // A root action is allowed only by the owner's click, or by his voice where the card says so (priv-ops.md section 8).
        if let Some((request, _, at)) = pending.get(request_id) {
            let age = root::window_age(*at, asked_end, std::time::Instant::now());
            if !root::may_allow(request, &decision, via, age, pending.values().filter(|(r, _, _)| r.root_action).count(), full_voice) {
                return false;
            }
        }
        match pending.remove(request_id) {
            Some((_, tx, _)) => tx.send((decision, via)).is_ok(),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_listed;
