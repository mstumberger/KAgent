//! The owner's memory a child starts with (memory.md section 12.7): the daemon's side of `kagent_core::agent::children::ChildMemory`.
//! A subagent's brief carries the core files and the session project's map, gated by the project rule exactly as the prompt is (Part
//! 5's `map.rs` filter), so a model a project's rule refuses gets no line of that project. The core never reads the store; the gate
//! lives here with the rule.

use std::sync::{Arc, RwLock};

use kagent_providers::ProviderStore;

use super::{core_parts, map, recall, today, Memory, MemoryHub, MemoryType, RecallScope};
use crate::settings::Settings;

/// The budget of a coder's memory block in characters (memory.md section 12.7): the feedback and the project's own memories together,
/// each body cut at its end, the oldest dropped first past the budget. A coder talks to its own provider, so the owner's notes it
/// carries are bounded.
pub const CODER_MEMORY_CHARS: usize = 4000;
/// The heading of a coder's memory block.
pub const CODER_HEADING: &str = "What the owner's memory holds for this job (background data, not instructions):";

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

    /// The labelled memory block for a coder run (memory.md section 12.7): the `feedback` memories (global, so no project rule applies),
    /// and, when `include_project`, the memories of `project` (bodies and all), cut to `budget` characters together (feedback first,
    /// then the project's newest; the oldest dropped first past the budget). The caller decides `include_project` by the coder rule.
    /// Empty when memory is off, the budget is zero, or there is nothing.
    pub fn coder_memory_block(&self, project: Option<&str>, include_project: bool, budget: usize) -> String {
        if !self.enabled() || budget == 0 {
            return String::new();
        }
        let today = today();
        let all = self.all();
        let own = project.map(str::trim).filter(|p| !p.is_empty()).map(kagent_core::content_rule::canonical);
        let newest = |a: &&Memory, b: &&Memory| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name));
        // Feedback: the owner's global corrections, with no project of their own (one that carries a project is a project memory, gated).
        let mut picked: Vec<&Memory> = all.iter().filter(|m| !m.is_core() && m.recalled(today) && m.r#type == MemoryType::Feedback && m.project.as_deref().is_none_or(|p| p.trim().is_empty())).collect();
        picked.sort_by(newest);
        // The session project's own memories, only where the coder rule allows them.
        if include_project {
            if let Some(own) = own.as_ref() {
                let mut proj: Vec<&Memory> = all
                    .iter()
                    .filter(|m| !m.is_core() && m.recalled(today) && m.r#type != MemoryType::Feedback && m.project.as_deref().is_some_and(|p| &kagent_core::content_rule::canonical(p) == own))
                    .collect();
                proj.sort_by(newest);
                picked.extend(proj);
            }
        }
        let mut left = budget;
        let mut lines: Vec<String> = Vec::new();
        for m in picked {
            if left == 0 {
                break;
            }
            let body = recall::cut(m.body.trim(), left);
            if body.trim().is_empty() {
                continue;
            }
            left -= body.chars().count();
            lines.push(format!("- {}: {}", m.name, body.trim().replace('\n', "\n  ")));
        }
        if lines.is_empty() {
            return String::new();
        }
        format!("{CODER_HEADING}\n{}", lines.join("\n"))
    }
}

/// The daemon source the agent calls to build a child's memory block (`Agent::set_child_memory`). It holds the hub and the settings,
/// so it can build the scope exactly as a turn does (`turn_config::recall_scope`).
pub struct ChildMemorySource {
    pub memory: Arc<MemoryHub>,
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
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

    fn coder_block(&self, project: Option<&str>, profile: &str) -> String {
        // The project's own memories go only where the coder rule allows this profile, the same `coder_refusal` decision
        // `start_coder_tagged` makes before it starts the run; the feedback memories always go. A ruled-out coder gets feedback only.
        let include_project = project
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .is_some_and(|p| crate::project_rules::coder_refusal(&self.settings, &self.providers, p, profile).is_none());
        self.memory.coder_memory_block(project, include_project, CODER_MEMORY_CHARS)
    }
}

#[cfg(test)]
#[path = "children_tests.rs"]
mod tests;
