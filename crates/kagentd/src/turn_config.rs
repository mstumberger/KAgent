//! The configuration of one turn (`AgentConfig`), built for every turn from the
//! settings: persona, language, enabled tools, the date, memory and the chat model's
//! context window are always current. The prompt is in two parts (context.md section 6.2).

use std::sync::{Arc, RwLock};

use kagent_core::agent::{AgentConfig, TurnContext};

use crate::{memory, prompt, settings, skills};

pub struct TurnConfig {
    pub settings: Arc<RwLock<settings::Settings>>,
    pub providers: Arc<kagent_providers::ProviderStore>,
    /// Refreshed at most every ten minutes (`machine.rs`).
    pub machine: Arc<crate::machine::MachineSnapshot>,
    pub skills: Arc<skills::SkillHub>,
    pub memory: Arc<memory::MemoryHub>,
    /// (name, group) of every registered tool.
    pub tool_index: Vec<(String, &'static str)>,
    /// The code graph: while its group is offered to the turn's project, its working rule is in block 2 (mcp-client.md section 10.6).
    pub code_graph: Option<Arc<crate::code_graph::CodeGraph>>,
}

impl TurnConfig {
    pub fn build(&self, turn: TurnContext) -> AgentConfig {
        let s = self.settings.read().unwrap();
        self.skills.refresh(&s.skills_config()); // first: new or edited skills are in this prompt
        let enabled: Vec<String> = self
            .tool_index
            .iter()
            .filter(|(n, g)| (s.tool_groups.is_empty() || s.tool_groups.iter().any(|x| x == g)) && !turn.off.hides_tool(n))
            .map(|(n, _)| n.clone())
            .collect();
        let memory_tools = enabled.iter().any(|n| kagent_core::tools::group_of(n) == "memory");
        let mode = serde_json::to_value(s.permission_mode).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        // Usable only: enabled, with the chat role, in a provider that is on (models.md section 2).
        let resolved = self.providers.usable(&s.chat_model);
        let context_tokens = resolved.as_ref().map(|r| r.config.context_window as usize).unwrap_or(0);
        // The memory block (memory.md section 2): the core files in the system text; the memories recalled by the words of this
        // turn's message, with only those the project rules let into this turn (its scope is every model its text may reach, memory.md
        // section 12.3, kept for its tools), go to the loop for a stored note after the message, so the system text stays the same.
        let scope = recall_scope(&turn, &s);
        if !turn.estimate {
            self.memory.set_scope(&turn.session_id, scope.clone());
        }
        let (memory_block, memory_rule, recalled) = self.memory.prompt_split_in(&s.memory_config(), &turn.user_text, context_tokens, memory_tools, Some(&scope));
        if !turn.estimate {
            self.memory.set_recalled(&turn.session_id, recalled);
        }
        let machine = self.machine.current();
        // The Brain as Settings > Models names it (prompt.rs, identity).
        let brain = match resolved.as_ref() {
            Some(r) if !r.model.name.trim().is_empty() && r.model.name != r.model.id => format!("{} ({}, {})", r.model.name, r.model.id, r.provider.name),
            Some(r) => format!("{} ({})", r.model.id, r.provider.name),
            None => s.chat_model.clone(),
        };
        // Only the skills the project rules let into this turn (skills.md section 13).
        let skills_index = self.skills.index_without(s.skills_config().index_budget_chars, Some(&scope), &turn.off);
        let input = prompt::PromptInput {
            persona_name: &s.persona.name,
            address: &s.persona.address,
            language: &s.persona.language,
            machine: &machine,
            tool_names: &enabled,
            skills_index: &skills_index,
            memory_block: &memory_block,
            memory_rule,
            permission_mode: &mode,
            now: chrono::Local::now(),
            brain: &brain,
            declare_core: s.declare_mode() == kagent_core::agent::declare::Declare::Core,
            whats_new: !turn.off.hides_skill("whats-new"),
        };
        let (system_prompt, mut session_prompt) = (prompt::build(&input), prompt::session(&input));
        let unattended = matches!(kagent_core::model::current_source(), kagent_core::model::CallSource::Task | kagent_core::model::CallSource::Subagent);
        if self.code_graph.as_ref().is_some_and(|g| !turn.off.hides_tool("mcp__code-graph__query_graph") && g.offered(turn.project.as_deref(), unattended)) {
            session_prompt.push("codeGraph", prompt::CODE_GRAPH_RULE);
        }
        // The model's own output limit is the only source: `options.maxOutputTokens` is no longer read (models.md section 6).
        let fallback = self.providers.usable(&s.fallback_model);
        AgentConfig {
            model_ref: s.chat_model.clone(),
            system_prompt: system_prompt.into(),
            session_prompt,
            max_iterations: s.max_iterations,
            options: kagent_core::model::ModelOptions {
                // The effort is the conversation's (picker.md section 4.2); `options.reasoningLevel` is no longer read.
                reasoning_level: None,
                max_output_tokens: resolved.as_ref().map(|r| r.config.max_output_tokens),
                temperature: s.options.temperature,
                response_schema: None,
                keep_alive: None,
                replay_reasoning: resolved.as_ref().is_some_and(|r| r.config.replay_reasoning),
            },
            privilege: s.privilege_method(),
            context_tokens,
            // A fallback that cannot be used is none: the turn then fails with the model's own error (models.md section 5).
            fallback_context_tokens: fallback.as_ref().map(|r| r.config.context_window as usize).unwrap_or(0),
            fallback_max_output: fallback.as_ref().map(|r| r.config.max_output_tokens),
            fallback_model_ref: fallback.as_ref().map(|_| s.fallback_model.clone()).unwrap_or_default(),
        }
    }
}

/// What a turn's text may reach (memory.md section 12.3): its project, and the conversation's or the job's model, the chat model, the
/// fallback and the fast model (compaction, a title). A route stands for its entries; the providers expand it.
pub fn recall_scope(turn: &TurnContext, s: &settings::Settings) -> memory::RecallScope {
    let mut refs: Vec<String> = Vec::new();
    for r in [&turn.model_ref, &s.chat_model, &s.fallback_model, &s.fast_model] {
        if !r.trim().is_empty() && !refs.contains(r) {
            refs.push(r.clone());
        }
    }
    memory::RecallScope { project: turn.project.clone().filter(|p| !p.trim().is_empty()), refs }
}

#[cfg(test)]
mod tests_left_out;
