//! Permission engine (static decision) and broker (asks a human, awaits the answer).
//!
//! Port of ZCode `core/src/permission/{service,broker}.ts` with fewer modes:
//! `read-only` denies anything mutating, `ask` asks for approval-gated calls, `trusted`
//! auto-allows unprivileged side effects. `always_ask` / privileged calls ask in every
//! mode and can never be satisfied by a stored rule.

use crate::audit::remote::RemoteOrigin;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::tool::CallAssessment;

/// Narrowest first: the order of the variants is how much a mode allows (`<` is narrower).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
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

/// Why a call that widens asks when a phone is behind it.
const PHONE_ASKS: &str = "asked from a phone, this needs your fingerprint or PIN";

/// An allowance for one conversation, and the Paired device whose click gave it (`None`: the owner at the machine).
struct SessionRule {
    rule: AllowRule,
    by: Option<RemoteOrigin>,
}

impl SessionRule {
    /// The allowance of a phone ends with the phone, also one whose click was on its way when the phone went out.
    fn holds(&self) -> bool {
        self.by.as_ref().is_none_or(|by| !by.stay.is_over())
    }
}

pub struct PermissionEngine {
    overrides: RwLock<std::collections::HashMap<String, ToolOverride>>,
    mode: RwLock<PermissionMode>,
    rules: RwLock<Vec<AllowRule>>,
    /// "Allow for this session" rules per session id: memory only, gone when the daemon
    /// stops, and never seen from another session.
    session_rules: RwLock<HashMap<String, Vec<SessionRule>>>,
    /// The sessions in plan mode (plan-todo.md section 2): memory only. The agent sets it
    /// with the session's meta, as it does the session rules; the plan step of `evaluate`
    /// reads it, so no mode, rule or override gets past it.
    planning: RwLock<HashSet<String>>,
    /// The conversations whose running turn nobody attends (a goal turn, session-goal.md section 6): memory only. A call of such a
    /// conversation, or of one below it, is judged by the rules of `ask` whatever the mode is, so nothing runs there that the owner
    /// would have been asked about.
    unattended: RwLock<HashSet<String>>,
    /// The conversation a conversation was started from (a subagent's parent): how a call below an unattended turn is found.
    parent_of: RwLock<Option<ParentOf>>,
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
            unattended: RwLock::new(HashSet::new()),
            parent_of: RwLock::new(None),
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
        self.add_session_rule_of(session_id, rule, None);
    }

    /// The same, given by the click of `by`: it ends when that device is out (remote.md section 10.2).
    pub fn add_session_rule_of(&self, session_id: &str, rule: AllowRule, by: Option<RemoteOrigin>) {
        let device = |by: &Option<RemoteOrigin>| by.as_ref().map(|by| by.device.clone());
        let mut rules = self.session_rules.write().unwrap();
        let list = rules.entry(session_id.to_string()).or_default();
        list.retain(SessionRule::holds);
        if !list.iter().any(|r| r.rule == rule && device(&r.by) == device(&by)) {
            list.push(SessionRule { rule, by });
        }
    }

    /// Forget the allowances that `whose` gave.
    pub fn forget_session_rules_of(&self, whose: impl Fn(Option<&RemoteOrigin>) -> bool) {
        let mut rules = self.session_rules.write().unwrap();
        rules.retain(|_, list| {
            list.retain(|r| !whose(r.by.as_ref()));
            !list.is_empty()
        });
    }

    /// Whether an allowance of this conversation covers the call.
    fn session_covers(&self, session_id: &str, tool: &str, call: &CallAssessment) -> bool {
        !session_id.is_empty() && self.session_rules.read().unwrap().get(session_id).is_some_and(|rules| rules.iter().any(|r| r.rule.tool == tool && call.rule_key.starts_with(&r.rule.prefix) && r.holds()))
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
        // Before everything else: what is refused in every mode (token-guard.md section 2).
        if let Some(reason) = &call.refuse {
            return Decision::Deny { reason: reason.clone() };
        }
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
        // A turn nobody attends is judged as in `ask`: `trusted` and `full` let nothing through there that would have asked the owner.
        let mode = match self.mode() {
            PermissionMode::Trusted | PermissionMode::Full if self.is_unattended(session_id) => PermissionMode::Ask,
            mode => mode,
        };
        if mode == PermissionMode::ReadOnly {
            return Decision::Deny {
                reason: "KAgent is in read-only mode; switch the permission mode to run this".into(),
            };
        }
        // Plan mode (plan-todo.md section 2): before anything that could allow the call.
        if let Some(reason) = crate::plan::plan_denial(self.is_planning(session_id), tool, call) {
            return Decision::Deny { reason: reason.into() };
        }
        // Asked in every mode, `full` included, before the destructive check and every override or rule (`full::asks_every_time`).
        if let Some(reason) = full::asks_every_time(call) {
            return Decision::Ask { reason };
        }
        // Destructive: asks in every mode (full control too), before overrides and rules.
        if call.destructive {
            return Decision::Ask { reason: destructive_reason(call) };
        }
        // What needs a Step-up on a route asks in every mode when a phone is behind the call, and its card is signed (remote.md section
        // 9.2): before `full`, `trusted`, an override, a remembered rule and the allow list. The machine itself is not asked more.
        if call.signed_from_phone() && crate::audit::remote::current().is_some() {
            return Decision::Ask { reason: PHONE_ASKS.into() };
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
            || self.session_covers(session_id, tool, call);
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

/// What the card of a destructive call says: the thing itself (`danger`), and "runs as root" before it for a command that does.
fn destructive_reason(call: &CallAssessment) -> String {
    if let Some(root) = call.ask_reason.clone().filter(|_| call.root_action) {
        return root;
    }
    let danger = call.danger.clone().unwrap_or_else(|| format!("can lose data or unsaved work: {}", call.summary));
    if call.privileged { format!("runs as root: {danger}") } else { danger }
}

mod origin;
pub use origin::{Origin, AGENT_SUMMARY_PREFIX};
pub mod voice_work;

/// The confinement of a destructive call to its conversation's project folder, the extra
/// allowance of full control (full-control.md section 2.1).
pub mod full;

pub mod root;
pub use root::{is_guard, root_confirmation, RootConfirm, GUARD_TOOLS, ROOT_VOICE_WINDOW};

mod broker;
pub use broker::{needs_step_up, AgentAsk, ApprovalDecision, ApprovalKind, ApprovalRequest, ApprovalVia, PermissionBroker};

mod unattended;
pub use unattended::ParentOf;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_listed;
