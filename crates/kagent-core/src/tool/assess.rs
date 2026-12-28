//! The contract of a tool: side effect, risk, the static contract and the per-call assessment (moved from tool.rs).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a tool can touch. Drives scheduling and permission decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SideEffect {
    None,
    Workspace,
    System,
    Kernel,
    Network,
    UserInteraction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolContract {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub side_effect: SideEffect,
    pub read_only: bool,
    pub destructive: bool,
    pub concurrency_safe: bool,
    pub needs_approval: bool,
    /// Ask in every permission mode, even `trusted`; never satisfied by a stored rule.
    pub always_ask: bool,
    pub privileged: bool,
    pub risk: Risk,
    pub default_timeout_ms: u64,
    pub max_timeout_ms: u64,
    pub max_output_bytes: usize,
    /// The result must reach the model whole (a skill's text, the tools `tool_search` found): a big result of this tool is not
    /// saved to a file with a preview (context.md sections 4.7 to 4.9).
    pub keep_whole: bool,
}

impl ToolContract {
    /// Read-only, unprivileged, parallel-safe defaults. Builders below tighten them.
    pub fn read_only(name: &str, description: &str, input_schema: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            side_effect: SideEffect::None,
            read_only: true,
            destructive: false,
            concurrency_safe: true,
            needs_approval: false,
            always_ask: false,
            privileged: false,
            risk: Risk::Low,
            default_timeout_ms: 15_000,
            max_timeout_ms: 60_000,
            max_output_bytes: 24_000,
            keep_whole: false,
        }
    }

    pub fn mutating(mut self, side_effect: SideEffect, risk: Risk) -> Self {
        self.side_effect = side_effect;
        self.read_only = false;
        self.concurrency_safe = false;
        self.needs_approval = true;
        self.risk = risk;
        self
    }

    /// The result is never replaced by a preview and a pointer.
    pub fn whole(mut self) -> Self {
        self.keep_whole = true;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn privileged(mut self) -> Self {
        self.privileged = true;
        self.always_ask = true;
        self
    }

    pub fn timeout(mut self, default_ms: u64, max_ms: u64) -> Self {
        self.default_timeout_ms = default_ms;
        self.max_timeout_ms = max_ms;
        self
    }
}

/// Capability resolved for one concrete call. Many tools are read-only for some inputs
/// (`systemd status`) and mutating for others (`systemd restart`), so the permission
/// engine and the scheduler look at this, not only at the static contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallAssessment {
    pub read_only: bool,
    pub needs_approval: bool,
    pub always_ask: bool,
    pub privileged: bool,
    pub concurrency_safe: bool,
    pub risk: Risk,
    /// Human readable one-liner shown on tool and approval cards.
    pub summary: String,
    /// Key an "always allow" rule matches against, e.g. `systemctl restart nginx`.
    pub rule_key: String,
    /// Potentially destructive (reboot, kill, delete...): always asks, in every mode,
    /// never covered by a remembered rule; by voice it needs an explicit confirmation.
    #[serde(default)]
    pub destructive: bool,
    /// Asks the first time in each conversation, in every mode but full control in chat, and always from voice and from an
    /// outside agent; a conversation's allowance (`allowSession`) covers the later calls (`coder_run`: the tool sees the folder).
    #[serde(default)]
    pub ask_first: bool,
    /// A call that needs approval and still only reads (`coder_run` with a plan profile: the tool sees the folder and changes
    /// nothing). Plan mode lets it through to its card, and by voice the conversation's allowance covers it (coders.md section 4).
    #[serde(default)]
    pub research: bool,
    /// Asks whenever the call comes from voice, Telegram or an outside agent, also when it is read-only: a program that
    /// is not KAgent's (an MCP server's tool) is never a free call from those places.
    #[serde(default)]
    pub remote_asks: bool,
    /// Why a privileged call asks, for its card, when the tool knows better than "privileged (root) action"
    /// (`shell` with `sudo` in the command text, tools.md section 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_reason: Option<String>,
    /// An update, upgrade or root shell command (priv-ops.md section 8): confirmed by a click, or in `full` by voice;
    /// refused from Telegram, tasks, workflows, subagents and outside agents.
    #[serde(default)]
    pub root_action: bool,
    /// A root action that cannot be said word for word (a long or unpronounceable command): by voice it is a card.
    #[serde(default)]
    pub unsayable: bool,
    /// What runs is the model's own text (a root shell command): a spoken yes counts only when KAgent itself, not the
    /// live model, read it out (priv-ops.md section 8). In a live session it is a card and a click.
    #[serde(default)]
    pub kagent_says: bool,
    /// A change of the network guard at the router (network-guard.md section 13.4, S-25): from voice it is confirmed like a root
    /// action (its card is `rootAction`; the owner's spoken "confirm" counts only in `full` from a live call and when `unsayable`
    /// is false), elsewhere it is the plain card of an `always_ask` call. It is not refused where root actions are.
    #[serde(default)]
    pub guard_action: bool,
    /// Asks in every mode, `full` included, and no stored rule or override answers it; its card is a plain one, so a spoken yes
    /// answers it (a resume of a conversation KAgent did not start, or one it cannot place: coders.md section 7.3, the owner's
    /// decision of 2026-12-16).
    #[serde(default)]
    pub full_asks: bool,
    /// Never runs where no owner can answer (home-assistant.md section 6.2: a lock, an alarm, a door): refused from Telegram, an
    /// outside agent, a task, a workflow and a subagent before any card, the places a root action is refused from.
    #[serde(default)]
    pub owner_only: bool,
    /// Never runs from a place nobody watches (a task, a workflow, a subagent, an outside agent), but runs where the owner writes,
    /// Telegram included, by the normal rules (home-assistant.md section 6.5: an ordinary device the owner did not list for that).
    #[serde(default)]
    pub attended_only: bool,
    /// The call changes what the agent is told, may do or may reach, what runs unattended, or a guard of the machine, as a route does
    /// that needs a Step-up from a phone (remote.md section 9.2). With a phone behind the call it asks in every mode and the yes is
    /// signed; from the machine itself the flag decides nothing.
    #[serde(default)]
    pub widens: bool,
    /// What a destructive call destroys, in one plain sentence with the concrete object, for its card (tools.md section 16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<String>,
    /// Why this call is refused in every permission mode, with no card and whatever was allowed (token-guard.md section 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refuse: Option<String>,
    /// This call's own time limit, when it needs more than the tool's (an upgrade: 31 minutes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl CallAssessment {
    pub fn from_contract(contract: &ToolContract, summary: String, rule_key: String) -> Self {
        Self {
            read_only: contract.read_only,
            needs_approval: contract.needs_approval,
            always_ask: contract.always_ask,
            privileged: contract.privileged,
            concurrency_safe: contract.concurrency_safe,
            risk: contract.risk,
            summary,
            rule_key,
            destructive: contract.destructive,
            ask_first: false,
            research: false,
            remote_asks: false,
            ask_reason: None,
            root_action: false,
            unsayable: false,
            kagent_says: false,
            guard_action: false,
            full_asks: false,
            owner_only: false,
            attended_only: false,
            widens: false,
            danger: None,
            refuse: None,
            timeout_ms: None,
        }
    }

    /// Mark this call as destructive (see `CallAssessment::destructive`): `danger` names what it destroys, on its card.
    pub fn destructive(mut self, danger: impl Into<String>) -> Self {
        self.destructive = true;
        self.danger = Some(danger.into());
        self.read_only = false;
        self.needs_approval = true;
        self
    }

    /// Mark this call as a read-only variant of a mutating tool.
    pub fn as_read_only(mut self) -> Self {
        self.read_only = true;
        self.needs_approval = false;
        self.always_ask = false;
        self.privileged = false;
        self.concurrency_safe = true;
        self.risk = Risk::Low;
        self.destructive = false;
        self.danger = None;
        self.ask_first = false;
        self.widens = false;
        self
    }

    /// Mark this call as one a phone's owner signs (see `CallAssessment::widens`).
    pub fn widening(mut self) -> Self {
        self.widens = true;
        self
    }

    /// Whether a phone behind this call makes it ask in every mode, for a signed yes (remote.md section 9.2).
    pub fn signed_from_phone(&self) -> bool {
        self.widens || self.guard_action || self.owner_only
    }
}
