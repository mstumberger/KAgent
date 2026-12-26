//! The related memories of a turn leave the system text (memory.md section 2, context.md section 6.3): the core files stay in the
//! session block; the memories recalled for the latest owner message go to the loop, which stores them once as a daemon note after
//! that message (`kagent_core::agent::recalled`). The project rule of memory.md section 12.3 decides both what is recalled and, at
//! every request, which entries of a stored note are sent.

use std::sync::Arc;

use kagent_core::agent::recalled::{Recall, RecalledMemory};

use super::{core_parts, map, recall, today, Memory, MemoryHub, MemorySection, RecallScope};

impl MemoryHub {
    /// What a turn's prompt and note need (memory.md section 2): the block of the core files (block 2 of the system text), whether the
    /// rule about saving memories belongs in the working rules, and the related memories of `user_text` that `scope` allows (the ones
    /// withheld are counted, as for `prompt_parts_in`).
    pub fn prompt_split_in(&self, section: &MemorySection, user_text: &str, context_tokens: usize, memory_tools: bool, scope: Option<&RecallScope>) -> (String, bool, Vec<RecalledMemory>) {
        if !section.enabled {
            return (String::new(), false, Vec::new());
        }
        let all = self.all();
        let caps = recall::Caps::new(context_tokens, section.recall_chars);
        let (user, machine) = core_parts(&all, caps.core);
        let (topics, held): (Vec<&Memory>, Vec<&Memory>) = all.iter().filter(|m| !m.is_core()).partition(|m| self.recall_allowed(m, scope));
        if section.recall_count > 0 {
            self.count_withheld(held, user_text);
        }
        let project = scope.and_then(|s| s.project.as_deref());
        let ranked = recall::rank_for(topics, user_text, usize::from(section.recall_count), today(), project);
        let related = recall::fit_related(ranked, caps.related).into_iter().map(|(m, body)| RecalledMemory { name: m.name.clone(), body }).collect();
        // The map (memory.md section 2) depends on the store and the session's project only, so the block stays the same from one message to the next.
        let map = map::memory_map(&all, project, map::MapCaps::new(context_tokens), &|m| self.recall_allowed(m, scope));
        (recall::prompt_block_with_map(&user, &machine, &map, &[]), memory_tools, related)
    }

    /// The memories recalled for the turn that starts now in `session_id`, kept until the loop takes them.
    pub fn set_recalled(&self, session_id: &str, recalled: Vec<RecalledMemory>) {
        let mut all = self.recall_rules.recalled.lock().unwrap();
        if recalled.is_empty() {
            all.remove(session_id);
        } else {
            all.insert(session_id.to_string(), recalled);
        }
    }
}

/// The loop's side of the hub (`Agent::set_recall`).
pub struct HubRecall(pub Arc<MemoryHub>);

impl Recall for HubRecall {
    fn take(&self, session_id: &str) -> Vec<RecalledMemory> {
        self.0.recall_rules.recalled.lock().unwrap().remove(session_id).unwrap_or_default()
    }

    /// The scope recorded for the turn now running in `session_id` decides, as for the prompt; a memory that is gone, a held one
    /// (`get` leaves it out, and `candidate` is checked again as the second layer, memory.md section 11.1), or a session with no
    /// scope, is withheld (fail closed).
    fn allowed(&self, session_id: &str, name: &str) -> bool {
        let Some(memory) = self.0.get(name).filter(|m| !m.candidate()) else { return false };
        self.0.recall_allowed(&memory, self.0.scope_of(session_id).as_ref())
    }
}

#[cfg(test)]
#[path = "recalled_tests.rs"]
mod tests;
