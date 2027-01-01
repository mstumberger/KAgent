//! The system text of a model request with the length of each of its sections (context.md section 8), and the one place that
//! assembles it for a turn and for the estimate. The sections only describe the string: what is sent is the string.

use std::ops::Deref;

use super::AgentConfig;
use crate::plan::ApprovedPlan;

/// The line of the folder's block that begins the notes of its `AGENTS.md` (`project::block`).
const NOTES_START: &str = "Project notes (AGENTS.md;";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// `rules`, `date`, `skills`, `memory`, `codeGraph`, `job`, `folder`, `agentsMd`, `suffix`, `planMode`, `plan`.
    pub id: &'static str,
    /// The bytes of the section in the text.
    pub len: usize,
    /// Named pieces inside the section (the memory files): each with its bytes.
    pub children: Vec<(String, usize)>,
}

/// A text and its sections, which together are as long as the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemText {
    text: String,
    sections: Vec<Section>,
}

impl SystemText {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add `text` as a section; an empty one is none.
    pub fn push(&mut self, id: &'static str, text: &str) {
        self.push_with(id, text, Vec::new());
    }

    pub fn push_with(&mut self, id: &'static str, text: &str, children: Vec<(String, usize)>) {
        if !text.is_empty() {
            self.text.push_str(text);
            self.sections.push(Section { id, len: text.len(), children });
        }
    }

    /// The folder's block (`project::block`): its `AGENTS.md` notes are a section of their own.
    pub fn push_folder(&mut self, block: &str) {
        let at = block.find(NOTES_START).unwrap_or(block.len());
        self.push("folder", &block[..at]);
        self.push("agentsMd", &block[at..]);
    }

    pub fn append(&mut self, other: &SystemText) {
        self.text.push_str(&other.text);
        self.sections.extend(other.sections.iter().cloned());
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn into_string(self) -> String {
        self.text
    }
}

impl Deref for SystemText {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for SystemText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// A plain text is the rules (a test, a caller with no sections).
impl From<String> for SystemText {
    fn from(text: String) -> Self {
        let mut out = Self::new();
        out.push("rules", &text);
        out
    }
}

impl From<&str> for SystemText {
    fn from(text: &str) -> Self {
        Self::from(text.to_string())
    }
}

/// The system text of a request: the static prompt, the session's part (the date, the skills, the memory, and what the loop added:
/// the job, the folder, a named skill), then the plan blocks. The mark's sentence is inserted when the request is sent.
pub(super) fn system_of(config: &AgentConfig, planning: bool, approved: Option<&ApprovedPlan>) -> SystemText {
    let mut system = config.system_prompt.clone();
    system.append(&config.session_prompt);
    if planning {
        system.push("planMode", crate::plan::PLAN_PROMPT);
    }
    if let Some(plan) = approved {
        system.push("plan", &crate::plan::approved_prompt(&plan.text));
    }
    system
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sections_are_as_long_as_the_text_and_the_folders_notes_are_their_own() {
        let mut t = SystemText::from("rules\n");
        t.push("date", "");
        t.push_folder(&super::super::project::block("/w/x", &Some("be brief".into())));
        assert_eq!(t.sections().iter().map(|s| s.id).collect::<Vec<_>>(), ["rules", "folder", "agentsMd"]);
        assert_eq!(t.sections().iter().map(|s| s.len).sum::<usize>(), t.len());
        let mut bare = SystemText::new();
        bare.push_folder(&super::super::project::block("/w/x", &None));
        assert_eq!(bare.sections().len(), 1);
    }
}
