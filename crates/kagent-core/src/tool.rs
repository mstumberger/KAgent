//! Tool contracts (port of ZCode `contracts/src/tools/contract.ts`), the `Tool` trait
//! and the registry.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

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
            timeout_ms: None,
        }
    }

    /// Mark this call as potentially destructive (see `CallAssessment::destructive`).
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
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
        self.ask_first = false;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PrivilegeMethod {
    #[default]
    Sudo,
    Pkexec,
    None,
}

/// Runtime context handed to every tool call.
#[derive(Clone)]
pub struct ToolContext {
    pub cancel: CancellationToken,
    pub timeout: Duration,
    pub privilege: PrivilegeMethod,
    pub max_output_bytes: usize,
    pub session_id: String,
    pub call_id: String,
    /// Daemon services (change journal, root helper). `None` in unit tests.
    pub services: Option<Arc<ToolServices>>,
}

/// Where a long root operation sends its progress events.
pub type ProgressSink = Arc<dyn Fn(crate::protocol::AgentEvent) + Send + Sync>;
/// The daemon's redactor of a tool output.
pub type Redactor = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Shared services tools may use for side effects that must be journaled.
pub struct ToolServices {
    pub journal: Arc<crate::journal::ChangeJournal>,
    /// Where a long root operation sends its progress lines (`toolProgress`, priv-ops.md section 6.5); `None`: nowhere.
    pub progress: std::sync::RwLock<Option<ProgressSink>>,
    pub priv_client: Arc<crate::tools::privop::PrivClient>,
    /// settings.desktop, updated when settings change.
    pub desktop: std::sync::RwLock<DesktopPrefs>,
    /// The daemon's hooks of the tool calls (hooks.md section 4); `None`: no hook runs.
    pub hooks: std::sync::RwLock<Option<Arc<dyn crate::agent::hooks::ToolHooks>>>,
    /// The daemon's redactor of every tool output (token-guard.md): it takes the API token
    /// out; `None`: outputs pass as they are.
    pub redact: std::sync::RwLock<Option<Redactor>>,
    /// Undo of changes that only the daemon can reverse (a calendar event): `undo_change`
    /// asks the handler of the journal record's `action`.
    pub undo: std::sync::RwLock<Vec<Arc<dyn UndoHandler>>>,
    /// What a call may receive of a project (routes.md sections 12.11, 12.12): the time tool, the list of changes and the file tools on
    /// KAgent's data ask it. `None` (a test, a tool run by hand): nothing is withheld, as before the rules.
    pub content: std::sync::RwLock<Option<Arc<crate::content_rule::ContentRules>>>,
}

/// What an undo did. Only a refusal keeps the change as it was: nothing was touched, so a caller who may undo it still can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoOutcome {
    /// Reversed: the change is saved as `Undone`.
    Done(String),
    /// Tried, and it did not work (it may be half undone): saved as `UndoFailed`.
    Failed(String),
    /// Refused before anything was touched: the change stays `Applied`.
    Refused(String),
}

impl UndoOutcome {
    pub fn ok(&self) -> bool {
        matches!(self, Self::Done(_))
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Done(d) | Self::Failed(d) | Self::Refused(d) => d,
        }
    }
}

/// Reverses a journaled change of one kind (`{"kind":"user","action":"<action>",...}`).
#[async_trait]
pub trait UndoHandler: Send + Sync {
    /// The `action` this handler reverses.
    fn action(&self) -> &'static str;
    /// Reverse it: whether it worked, and what to tell the owner.
    async fn undo(&self, undo: &Value) -> (bool, String);
    /// The same, knowing the call that asked (`undo_change` passes its context). A handler that must tell the owner's own window
    /// from a model's call, or that refuses before it touches anything, overrides it and answers `Refused` for such a refusal.
    async fn undo_from(&self, undo: &Value, _ctx: &ToolContext) -> UndoOutcome {
        match self.undo(undo).await {
            (true, d) => UndoOutcome::Done(d),
            (false, d) => UndoOutcome::Failed(d),
        }
    }
}

impl ToolServices {
    pub fn new(journal: Arc<crate::journal::ChangeJournal>, priv_client: Arc<crate::tools::privop::PrivClient>) -> Self {
        Self { journal, priv_client, progress: Default::default(), desktop: Default::default(), hooks: Default::default(), redact: Default::default(), undo: Default::default(), content: Default::default() }
    }
}

/// User preferences for desktop tools (settings.json `desktop`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DesktopPrefs {
    /// Preferred editor id (`vscode`, `kate`, `idea`, ...); empty = auto.
    pub editor: String,
    /// Folders whose children are projects; empty = built-in defaults.
    pub project_roots: Vec<String>,
}

impl ToolContext {
    /// Context for direct tool runs (tests, examples, `/api/system`).
    pub fn standalone(timeout: Duration, max_output_bytes: usize) -> Self {
        Self {
            cancel: CancellationToken::new(),
            timeout,
            privilege: PrivilegeMethod::None,
            max_output_bytes,
            session_id: String::new(),
            call_id: String::new(),
            services: None,
        }
    }

    /// The rules of what this call may receive of a project, when the daemon installed them.
    pub fn content_rules(&self) -> Option<Arc<crate::content_rule::ContentRules>> {
        self.services.as_ref().and_then(|s| s.content.read().ok().and_then(|c| c.clone()))
    }

    pub fn desktop_prefs(&self) -> DesktopPrefs {
        self.services.as_ref().map(|s| s.desktop.read().unwrap().clone()).unwrap_or_default()
    }

    pub fn services(&self) -> anyhow::Result<&ToolServices> {
        self.services.as_deref().ok_or_else(|| anyhow::anyhow!("no daemon services in this context"))
    }
}

/// What kind of result a tool gave (agent-loop.md B.1): the loop and the UI tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResultKind {
    #[default]
    Ok,
    Error,
    /// Nothing changed and the model must act differently (refused, queued, asked).
    NotDone,
    /// Only displayed to the owner; nothing was changed.
    Shown,
    /// Part of the job is done.
    Partial,
    /// Whether the effect exists is not known (a call that may have created something timed out): look it up before repeating it
    /// (agent-loop.md B.4).
    UnknownOutcome,
    /// A read that stopped part way: what was read is listed, the rest is named; never "none found".
    Incomplete,
}

/// What settles the outcome of a call that creates something outside the conversation (agent-loop.md B.4): the thing in words, the lookup
/// in words and the tools that are that lookup (an exact name, or a prefix that ends in `*`), and the values that identify the thing (the
/// engine makes the idempotency key from them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutcomeLookup {
    pub what: String,
    pub lookup: String,
    pub tools: Vec<String>,
    pub identity: String,
}

#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    pub kind: ResultKind,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: false, kind: ResultKind::Ok }
    }
    pub fn error(content: impl Into<String>) -> Self {
        Self { content: content.into(), is_error: true, kind: ResultKind::Error }
    }
    pub fn json(value: &Value) -> Self {
        Self::ok(serde_json::to_string_pretty(value).unwrap_or_default())
    }
    /// Nothing was done, and the model is told what to do instead: `not done: <what>. Next: <next>.`
    pub fn not_done(what: &str, next: &str) -> Self {
        Self { content: format!("not done: {}. Next: {}.", sentence(what), sentence(next)), is_error: true, kind: ResultKind::NotDone }
    }
    /// Only shown to the owner (a page, a window, a notification): `shown to the owner: <what>. Nothing was changed.`
    pub fn shown(what: &str) -> Self {
        Self { content: format!("shown to the owner: {}. Nothing was changed.", sentence(what)), is_error: false, kind: ResultKind::Shown }
    }
    /// The outcome is not known; the engine names the lookup and the key: `outcome unknown: <what> may or may not have happened. Do not
    /// repeat it yet. Next: look it up with <lookup>. Idempotency key: <key>.`
    pub fn unknown_outcome(what: &str, lookup: &str, key: &str) -> Self {
        Self { content: format!("outcome unknown: {} may or may not have happened. Do not repeat it yet. Next: look it up with {}. Idempotency key: {key}.", sentence(what), sentence(lookup)), is_error: true, kind: ResultKind::UnknownOutcome }
    }
    /// A tool that knows its request went out and its answer was lost: the engine turns it into `unknown_outcome` with the lookup.
    pub fn unknown(reason: &str) -> Self {
        Self { content: sentence(reason).to_string(), is_error: true, kind: ResultKind::UnknownOutcome }
    }
    /// A read that stopped part way: `incomplete: <found>. Not read: <missing>. This is not "none found". Next: <next>.`
    pub fn incomplete(found: &str, missing: &str, next: &str) -> Self {
        Self { content: format!("incomplete: {}. Not read: {}. This is not \"none found\". Next: {}.", sentence(found), sentence(missing), sentence(next)), is_error: false, kind: ResultKind::Incomplete }
    }
    /// Part of the job is done: `partly done: <done>. Missing: <missing>. Next: <next>.`
    pub fn partial(done: &str, missing: &str, next: &str) -> Self {
        Self {
            content: format!("partly done: {}. Missing: {}. Next: {}.", sentence(done), sentence(missing), sentence(next)),
            is_error: false,
            kind: ResultKind::Partial,
        }
    }
}

/// `text` without surrounding space and without a trailing period (the helpers add one).
fn sentence(text: &str) -> &str {
    text.trim().trim_end_matches('.')
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn contract(&self) -> &ToolContract;

    /// Resolve the per-call capability. Default: the static contract.
    fn assess(&self, input: &Value) -> CallAssessment {
        let c = self.contract();
        let summary = format!("{} {}", c.name, compact_json(input, 120));
        CallAssessment::from_contract(c, summary, c.name.clone())
    }

    /// Look up what the card or the spoken question has to say, before `assess` (which is
    /// not async and cannot read from the network). Called before every `assess` of a call
    /// that runs, and by the voice path before it asks. Default: nothing to look up.
    async fn prime(&self, _input: &Value) {}

    /// `prime` for a tool whose lookup needs the call's context (the root helper's simulation of an upgrade). Default:
    /// `prime`.
    async fn prime_with(&self, input: &Value, _ctx: &ToolContext) {
        self.prime(input).await
    }

    /// A refusal the tool knows before anyone is asked (the root shell switched off): the call ends with it and no card
    /// or spoken question appears. Default: none.
    async fn precheck(&self, _input: &Value, _ctx: &ToolContext) -> Option<String> {
        None
    }

    /// Dry-run text shown on the approval card before the user decides (apt simulation,
    /// old -> new value, file diff). Only called when the call needs approval.
    async fn preview(&self, _input: &Value, _ctx: &ToolContext) -> Option<String> {
        None
    }

    /// For a call that creates something outside the conversation (agent-loop.md B.4): the lookup that settles its outcome. Default: none.
    fn outcome(&self, _input: &Value) -> Option<OutcomeLookup> {
        None
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput>;
}

pub fn compact_json(value: &Value, max: usize) -> String {
    let s = value.to_string();
    if s.len() <= max {
        s
    } else {
        format!("{}...", crate::util::truncate_str(&s, max))
    }
}

/// Tool specification as sent to models (name, description, JSON schema).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Tools that come and go while the daemon runs (the tools of MCP servers, `mcp-client.md`). The registry asks it after its own
/// tools, so a source never shadows a built-in.
#[async_trait]
pub trait ToolSource: Send + Sync {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>>;
    fn tools(&self) -> Vec<Arc<dyn Tool>>;
    /// Whether the tool may be offered and run now. A tool that is not enabled is refused at execution too.
    fn enabled(&self, name: &str) -> bool;
    /// Whether the tool is offered to (and may run in) a session in folder `project` (`None`: no folder); `unattended`: a task, a
    /// workflow worker or a subagent. Asked at every request and again when a call runs. Default: everywhere `enabled` says.
    fn offered_in(&self, _name: &str, _project: Option<&str>, _unattended: bool) -> bool {
        true
    }
    /// The kill switch: end whatever the source runs.
    async fn stop_all(&self);
}

#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
    source: Option<Arc<dyn ToolSource>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        let name = tool.contract().name.clone();
        assert!(!self.tools.contains_key(&name), "duplicate tool {name}");
        self.tools.insert(name, tool);
    }

    /// A source of tools that change (`ToolSource`); the daemon sets one.
    pub fn with_source(&mut self, source: Arc<dyn ToolSource>) {
        self.source = Some(source);
    }

    pub fn source(&self) -> Option<&Arc<dyn ToolSource>> {
        self.source.as_ref()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned().or_else(|| self.source.as_ref().and_then(|s| s.get(name)))
    }

    fn all(&self) -> Vec<Arc<dyn Tool>> {
        let mut all: Vec<Arc<dyn Tool>> = self.tools.values().cloned().collect();
        if let Some(source) = &self.source {
            all.extend(source.tools().into_iter().filter(|t| !self.tools.contains_key(&t.contract().name)));
        }
        all
    }

    pub fn contracts(&self) -> Vec<ToolContract> {
        self.all().iter().map(|t| t.contract().clone()).collect()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.all()
            .iter()
            .map(|t| {
                let c = t.contract();
                ToolSpec {
                    name: c.name.clone(),
                    description: c.description.clone(),
                    input_schema: c.input_schema.clone(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helpers_have_a_fixed_wording_and_a_kind() {
        let n = ToolOutput::not_done("the setting", "ask the owner");
        assert_eq!((n.content.as_str(), n.is_error, n.kind), ("not done: the setting. Next: ask the owner.", true, ResultKind::NotDone));
        let s = ToolOutput::shown("the settings page");
        assert_eq!((s.content.as_str(), s.is_error, s.kind), ("shown to the owner: the settings page. Nothing was changed.", false, ResultKind::Shown));
        let p = ToolOutput::partial("3 of 5 files", "2 files are read-only", "ask the owner");
        assert_eq!(
            (p.content.as_str(), p.is_error, p.kind),
            ("partly done: 3 of 5 files. Missing: 2 files are read-only. Next: ask the owner.", false, ResultKind::Partial)
        );
        // A trailing period is not doubled.
        assert_eq!(ToolOutput::not_done("it failed.", "retry. ").content, "not done: it failed. Next: retry.");
        assert_eq!((ToolOutput::ok("x").kind, ToolOutput::error("x").kind), (ResultKind::Ok, ResultKind::Error));
        let u = ToolOutput::unknown_outcome("the ticket \"Fix it\" (the call timed out)", "tickets list with text \"Fix it\"", "ik_0123456789ab");
        assert_eq!((u.content.as_str(), u.is_error, u.kind), ("outcome unknown: the ticket \"Fix it\" (the call timed out) may or may not have happened. Do not repeat it yet. Next: look it up with tickets list with text \"Fix it\". Idempotency key: ik_0123456789ab.", true, ResultKind::UnknownOutcome));
        let i = ToolOutput::incomplete("12 events of 2 calendars", "the pages of \"Work\" after the 10th", "narrow the range");
        assert_eq!((i.content.as_str(), i.is_error, i.kind), ("incomplete: 12 events of 2 calendars. Not read: the pages of \"Work\" after the 10th. This is not \"none found\". Next: narrow the range.", false, ResultKind::Incomplete));
    }
}
