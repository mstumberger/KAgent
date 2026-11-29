//! Which tools a model request declares (agent-loop.md section D): everything (`all`), or the core set, the tools found with
//! `tool_search` in this conversation and the groups the latest message hints (`core`). Declaring is for the size of the prompt
//! and never a permission: a call is looked up, assessed and asked about whether its tool was declared or not (`calls.rs`).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::Agent;
use crate::protocol::ToolCall;
use crate::tool::ToolSpec;
use crate::tools::discover::{CORE_TOOLS, TOOL_NAME};

/// At most this many found tools are kept for a conversation; the oldest go first.
pub const MAX_FOUND: usize = 40;

/// `tools.declare` (config.md section 11.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Declare {
    #[default]
    All,
    Core,
}

/// Where `tools.declare` is read before each model request. Unset: `all`.
pub type DeclareSource = Arc<dyn Fn() -> Declare + Send + Sync>;

impl Agent {
    pub fn set_declare_source(&self, source: DeclareSource) {
        *self.declare.lock().unwrap() = Some(source);
    }

    pub fn declare_mode(&self) -> Declare {
        let source = self.declare.lock().unwrap().clone();
        source.map_or(Declare::All, |read| read())
    }

    /// The tools `session_id` may use now, for `tool_search`.
    pub fn tools_for_search(&self, session_id: &str) -> Vec<ToolSpec> {
        self.tools_for(session_id)
    }

    /// The tools found in the conversation, oldest first.
    pub fn found(&self, session_id: &str) -> Vec<String> {
        self.found.lock().unwrap().get(session_id).cloned().unwrap_or_default()
    }

    /// Declare these tools from the next request on, until a compaction.
    pub fn mark_found(&self, session_id: &str, names: impl IntoIterator<Item = String>) {
        let mut all = self.found.lock().unwrap();
        let found = all.entry(session_id.to_string()).or_default();
        for name in names {
            found.retain(|n| *n != name);
            found.push(name);
        }
        let over = found.len().saturating_sub(MAX_FOUND);
        found.drain(..over);
    }

    /// A compaction ends what was found: the summary is shorter, and the tools may be found again.
    pub(crate) fn clear_found(&self, session_id: &str) {
        self.found.lock().unwrap().remove(session_id);
    }

    /// A tool called by its exact name counts as found.
    pub(crate) fn found_by_call(&self, session_id: &str, calls: &[ToolCall]) {
        if self.declare_mode() == Declare::Core {
            self.mark_found(session_id, calls.iter().filter(|c| !CORE_TOOLS.contains(&c.name.as_str()) && self.tools.get(&c.name).is_some()).map(|c| c.name.clone()));
        }
    }

    /// The tools a model request of `session_id` declares: the enabled ones, narrowed by `tools.declare`, then cut to the window
    /// (`budget_tools`). `hint` is the latest owner message. The loop and the measurements use this one.
    pub fn request_tools(&self, session_id: &str, hint: &str, context_tokens: usize) -> Vec<ToolSpec> {
        let declared = self.declared(session_id, self.tools_for(session_id), hint);
        crate::context::budget_tools(declared, context_tokens, 0.35, hint)
    }

    /// The specs a request declares (before the window cut). `hint` is the latest owner message. With `tool_search` missing
    /// (not registered, or its group off) nothing could find a tool, so everything is declared.
    pub(crate) fn declared(&self, session_id: &str, specs: Vec<ToolSpec>, hint: &str) -> Vec<ToolSpec> {
        if self.declare_mode() == Declare::All || !specs.iter().any(|s| s.name == TOOL_NAME) {
            return specs;
        }
        let found = self.found(session_id);
        let hinted = crate::context::hinted_groups(hint);
        specs.into_iter().filter(|s| CORE_TOOLS.contains(&s.name.as_str()) || found.contains(&s.name) || hinted.contains(&crate::tools::group_of(&s.name))).collect()
    }
}
