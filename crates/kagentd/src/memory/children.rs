//! The owner's memory a child starts with (memory.md section 12.7): the daemon's side of `kagent_core::agent::children::ChildMemory`.
//! A subagent's brief carries the core files and the session project's map, gated by the project rule exactly as the prompt is (Part
//! 5's `map.rs` filter), so a model a project's rule refuses gets no line of that project. The core never reads the store; the gate
//! lives here with the rule.

use std::sync::{Arc, RwLock};

use super::{core_parts, map, recall, MemoryHub, RecallScope};
use crate::settings::Settings;

impl MemoryHub {
    /// The labelled memory block for a subagent of `project` (the map shows only this project), whose brief is sent to the models in
    /// `scope.refs` (its window is `context_tokens`, 0 for the full caps): the core files, then the project's map, as the prompt block
    /// of memory.md section 2. The map goes through the same project-rule filter as a turn (`recall_allowed`); `scope.project` is left
    /// unset so a project memory is gated by whether its rule allows the brief's models, the same decision `start_child` makes before
    /// it starts the child (a model the rule refuses gets no line of the project's map). Empty when memory is off or there is nothing.
    pub fn subagent_map_block(&self, project: Option<&str>, scope: &RecallScope, context_tokens: usize) -> String {
        if !self.enabled() {
            return String::new();
        }
        let all = self.all();
        let core_cap = recall::Caps::new(context_tokens, self.section().recall_chars).core;
        let (user, machine) = core_parts(&all, core_cap);
        let map = map::memory_map(&all, project, map::MapCaps::new(context_tokens), &|m| self.recall_allowed(m, Some(scope)));
        recall::prompt_block_with_map(&user, &machine, &map, &[])
    }
}

/// The daemon source the agent calls to build a child's memory block (`Agent::set_child_memory`). It holds the hub and the settings,
/// so it can build the scope exactly as a turn does (`turn_config::recall_scope`).
pub struct ChildMemorySource {
    pub memory: Arc<MemoryHub>,
    pub settings: Arc<RwLock<Settings>>,
}

impl kagent_core::agent::children::ChildMemory for ChildMemorySource {
    fn subagent_block(&self, project: Option<&str>, model_ref: &str, context_tokens: usize) -> String {
        // The model the subagent's brief is sent to: the one the call resolved, else the chat model (as `start_child` resolves it).
        // Only this model gates the project's map here, the same model `rule_refuses_model` checks before the child starts; the
        // fallback and the fast model are guarded at send time by the provider layer (routes.md section 12.5).
        let model = {
            let s = self.settings.read().unwrap();
            if model_ref.trim().is_empty() { s.chat_model.trim().to_string() } else { model_ref.trim().to_string() }
        };
        let scope = RecallScope { project: None, refs: if model.is_empty() { Vec::new() } else { vec![model] } };
        self.memory.subagent_map_block(project, &scope, context_tokens)
    }
}

#[cfg(test)]
#[path = "children_tests.rs"]
mod tests;
