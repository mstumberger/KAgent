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

/// The text that hints the tool groups of a request (context.md section 4.4): the latest owner message (text, voice, Telegram, a
/// task's prompt), never a report of a subagent or a background task; a session with none (a subagent) takes the goal of its job.
pub(crate) fn hint_of(messages: &[crate::protocol::Message]) -> String {
    use crate::protocol::Via;
    let owners = messages.iter().rev().find(|m| m.is_user_turn() && matches!(m.via, Via::Text | Via::Voice | Via::Telegram | Via::Task));
    match owners {
        Some(m) => m.content.clone(),
        None => messages.iter().rev().find(|m| m.is_user_turn()).map(|m| job_goal(&m.content).to_string()).unwrap_or_default(),
    }
}

/// The goal of a subagent's job text (`children::job_text`, `brief::Brief::render`): what stands after "Your job:", and of a
/// brief only its "Goal:" paragraph. The digest of the parent and the fixed words of a brief ("the limits of your profile",
/// "what needs the owner") are not what the job is about and hint nothing: a brief's own words once declared the agent group
/// to a child with a 256-token window and left no room for the tools of its job.
fn job_goal(text: &str) -> &str {
    let job = text.rsplit_once("Your job:\n").map_or(text, |(_, job)| job);
    match job.strip_prefix("Goal: ") {
        Some(goal) => goal.split("\n\n").next().unwrap_or(goal),
        None => job,
    }
}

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
        // The declared set, the previous request's end and the time note start again too (context.md section 6.3).
        self.clear_cache_state(session_id);
    }

    /// A tool called by its exact name counts as found.
    pub(crate) fn found_by_call(&self, session_id: &str, calls: &[ToolCall]) {
        if self.declare_mode() == Declare::Core {
            self.mark_found(session_id, calls.iter().filter(|c| !CORE_TOOLS.contains(&c.name.as_str()) && self.tools.get(&c.name).is_some()).map(|c| c.name.clone()));
        }
    }

    /// The tools a model request of `session_id` declares: the enabled ones, narrowed by `tools.declare`, then cut to the window
    /// (`budget_tools`). `hint` is the latest owner message. The loop and the measurements use this one. On a window of 32,000
    /// tokens or more, the tools declared earlier in the conversation stay and the set is ordered by name (D.1, context.md 6.3).
    pub fn request_tools(&self, session_id: &str, hint: &str, context_tokens: usize) -> Vec<ToolSpec> {
        let available = self.tools_for(session_id);
        let declared = self.declared(session_id, available.clone(), hint);
        let now = crate::context::budget_tools(declared, context_tokens, 0.35, hint);
        if !super::cache::grows(context_tokens) {
            return now;
        }
        self.with_kept(session_id, available, &now)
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

#[cfg(test)]
mod tests {
    use super::{hint_of, job_goal};
    use crate::protocol::{Message, Via};

    #[test]
    fn a_subagents_hint_is_the_goal_of_its_job_not_the_words_of_the_brief() {
        let job = "What the conversation you were started from is about (a digest):\nUser: use a worker for each file\n\nYour job:\nGoal: count the lines of a.rs\n\nWhat is already known: nothing stated.\n\nBudget: the limits of your profile.";
        assert_eq!(job_goal(job), "count the lines of a.rs", "not the digest, not the brief's fixed words");
        assert_eq!(job_goal("Your job:\nlist the failed units"), "list the failed units", "a job without a brief is its whole text");
        assert_eq!(job_goal("restart nginx"), "restart nginx");
        assert!(crate::context::hinted_groups(job_goal(job)).is_empty() && !crate::context::hinted_groups(job).is_empty());
        assert_eq!(hint_of(&[Message::user(job).with_via(Via::Agent)]), "count the lines of a.rs", "a session with no owner message");
    }

    #[test]
    fn the_hint_is_the_owners_latest_message_not_a_report() {
        let owner = Message::user("build the plugin");
        let report = Message::user("[Task bg_1a2b3c4d finished, exit 0]\nOpen questions: none").with_via(Via::Agent);
        let note = Message::user("[note from the daemon]").with_via(Via::Note);
        assert_eq!(hint_of(&[owner.clone(), report.clone(), note.clone()]), "build the plugin", "a report and a note are not the owner's");
        assert_eq!(hint_of(&[owner, report.clone(), Message::user("play some music").with_via(Via::Voice)]), "play some music");
        // A subagent's only user message is its job, sent by the agent.
        assert_eq!(hint_of(&[Message::user("Your job: read the logs").with_via(Via::Agent), note]), "Your job: read the logs");
        assert_eq!(hint_of(&[]), "");
    }
}
