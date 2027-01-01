//! The `Agent` struct and its constructor and plain accessors; moved from agent/mod.rs.

use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use super::{cache, children, conduct, declare, folders, hooks, notes, notice, outside, project_rules, recalled, results, routes, side, spend, tap, title, vision};
use super::{AgentConfig, AgentDeps, CompactionSource, ConfigSource, GroupGate, RuleSink, Sessions, TurnContext};
use crate::model::ModelClient;
use crate::permission::{PermissionBroker, PermissionEngine};
use crate::protocol::AgentEvent;
use crate::session::SessionStore;
use crate::tool::ToolRegistry;

pub struct Agent {
    pub(crate) audit: Option<Arc<crate::audit::AuditLog>>,
    pub(crate) model: Arc<dyn ModelClient>,
    pub(super) tools: Arc<ToolRegistry>,
    pub(super) permissions: Arc<PermissionEngine>,
    pub(super) broker: Arc<PermissionBroker>,
    pub(super) store: SessionStore,
    pub(crate) events: broadcast::Sender<AgentEvent>,
    pub(super) config: ConfigSource,
    pub(super) on_rules_changed: Option<RuleSink>,
    pub(super) sessions: Sessions,
    /// Session titles refined in the background (see `title.rs`).
    pub(super) refined: title::Refined,
    pub(super) tool_groups: Mutex<Option<Vec<String>>>,
    /// Groups behind a switch (`set_group_gate`).
    pub(super) group_gates: Mutex<Vec<(&'static str, GroupGate)>>,
    pub(super) services: Option<Arc<crate::tool::ToolServices>>,
    pub(super) compaction: Mutex<Option<CompactionSource>>,
    /// The subagents of this run and what a restricted session may do (`children.rs`).
    pub(crate) children: children::Children,
    /// The daemon's hooks of the loop, and the context they added (`hooks.rs`).
    pub(crate) hooks: hooks::HookState,
    /// Providers that failed and have not answered since (`notice.rs`).
    pub(crate) failing: notice::Failing,
    /// Notes of the daemon into running turns (`notes.rs`).
    pub(crate) notes: notes::Notes,
    /// `tools.declare` and the tools found with `tool_search`, by session (`declare.rs`).
    pub(super) declare: Mutex<Option<declare::DeclareSource>>,
    pub(super) found: Mutex<std::collections::HashMap<String, Vec<String>>>,
    /// What keeps the start of a conversation's requests the same for a provider's prompt cache (`cache.rs`).
    pub(crate) cache: cache::CacheState,
    /// Told first by the kill switch, whichever door it was pressed at.
    pub(super) on_stop_all: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Where the conversations that switched on "Record for tests" are written (`recording.rs`).
    pub(super) recorder: Mutex<Option<Arc<crate::recording::Recorder>>>,
    /// Who reads images for a Brain (`vision.rs`).
    pub(super) vision: Mutex<Option<vision::VisionSource>>,
    /// The text of images read on this machine, when the daemon has OCR (`vision.rs`).
    pub(super) local_reader: Mutex<Option<Arc<dyn vision::LocalReader>>>,
    /// What was read locally, by `<session>:<image>`: `None` is "could not be read".
    pub(super) local_read: Mutex<std::collections::HashMap<String, Option<vision::LocalText>>>,
    /// The daemon's routes (`routes.rs`).
    pub(super) routes: Mutex<Option<Arc<dyn routes::Routes>>>,
    /// The provider rules per project (routes.md section 12), from the daemon. Unset: no rule anywhere.
    pub(super) project_rules: Mutex<Option<Arc<dyn project_rules::ProjectRules>>>,
    /// Descriptions made for an image that was not stored with one, by `<session>:<image>`.
    pub(super) described: Mutex<std::collections::HashMap<String, String>>,
    /// The outside agents whose calls run now (`outside.rs`).
    pub(super) callers: outside::Callers,
    /// The workflow engine's ear on the answers of every session (`tap.rs`).
    pub(crate) tap: tap::TapSlot,
    /// The project checks a workflow run of this agent is running: its Stop all cancels them (workflows.md section 16.4).
    pub(crate) checks: Arc<crate::workflow::checks::run::LiveChecks>,
    /// The spend guard: its source, the notes given and a switch card's answer (`spend.rs`).
    pub(crate) spend: spend::SpendState,
    /// Big results saved to files, the reads that answer "unchanged" and the repeat note (`results.rs`).
    pub(crate) results: results::ResultsState,
    /// The memories recalled for a turn and their project rule, from the daemon (`recalled.rs`).
    pub(super) recall: Mutex<Option<Arc<dyn recalled::Recall>>>,
    /// The owner's memory a child starts with, under the project rule (memory.md section 12.7), from the daemon. Unset: no memory in a brief.
    pub(super) child_memory: Mutex<Option<Arc<dyn children::ChildMemory>>>,
    /// The folder of each loaded session, read without waiting (`folders.rs`).
    pub(crate) folders: folders::Folders,
    /// What each loaded conversation leaves out (context.md section 10).
    pub(crate) left_out: super::left_out::LeftOut,
    /// Calls whose card only a click answers (`root_calls.rs`, network-guard.md section 13.5).
    pub(super) click_only: Mutex<std::collections::HashSet<String>>,
    pub(crate) conduct: conduct::ConductState, // agent-loop.md section I, `attended.rs`
    pub(super) side: side::SideState, // side-question.md
}

impl Agent {
    pub fn new(deps: AgentDeps) -> Arc<Self> {
        Arc::new(Self {
            audit: deps.audit,
            model: deps.model,
            tools: deps.tools,
            permissions: deps.permissions,
            broker: deps.broker,
            store: deps.store,
            events: deps.events,
            config: deps.config,
            on_rules_changed: deps.on_rules_changed,
            sessions: Arc::new(Mutex::new(std::collections::HashMap::new())),
            refined: Default::default(),
            tool_groups: Mutex::new(None),
            group_gates: Mutex::new(Vec::new()),
            services: deps.services,
            compaction: Mutex::new(None),
            children: Default::default(),
            hooks: hooks::HookState::new(deps.hooks),
            failing: Default::default(),
            notes: Default::default(),
            declare: Mutex::new(None),
            found: Mutex::new(std::collections::HashMap::new()),
            cache: Default::default(),
            on_stop_all: Mutex::new(None),
            recorder: Mutex::new(None),
            vision: Mutex::new(None),
            local_reader: Mutex::new(None),
            local_read: Mutex::new(std::collections::HashMap::new()),
            routes: Mutex::new(None),
            project_rules: Mutex::new(None),
            described: Mutex::new(std::collections::HashMap::new()),
            callers: Default::default(),
            tap: Default::default(),
            checks: Default::default(),
            spend: Default::default(),
            results: Default::default(),
            recall: Mutex::new(None),
            child_memory: Mutex::new(None),
            click_only: Mutex::new(std::collections::HashSet::new()),
            folders: Default::default(),
            left_out: Default::default(),
            conduct: Default::default(),
            side: Default::default(),
        })
    }

    pub fn tools(&self) -> &Arc<ToolRegistry> {
        &self.tools
    }
    pub fn store(&self) -> &SessionStore {
        &self.store
    }
    pub fn broker(&self) -> &Arc<PermissionBroker> {
        &self.broker
    }
    pub fn permissions(&self) -> &Arc<PermissionEngine> {
        &self.permissions
    }
    pub fn audit(&self) -> Option<&Arc<crate::audit::AuditLog>> {
        self.audit.as_ref()
    }
    pub fn services(&self) -> Option<&Arc<crate::tool::ToolServices>> {
        self.services.as_ref()
    }

    /// The configuration for no turn in particular (live voice, compaction): the source
    /// is asked with an empty context, so it sees no user message.
    pub fn config(&self) -> AgentConfig {
        (self.config)(TurnContext::default())
    }
}
