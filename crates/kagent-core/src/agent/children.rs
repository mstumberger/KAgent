//! Subagents (agents.md sections 2 and 3): a second agent loop with its own session,
//! system prompt, model and tools, started by the main agent for one job. This file holds
//! the orchestration: what a child session may do (its tool groups, read-only, no
//! subagents of its own), starting children under the concurrency limit, telling the
//! parent how a child ended, and the path a background task's completion takes too.
//!
//! The tools themselves are `tools::agents`; the profiles are the daemon's
//! (`kagentd/src/subagents`) and reach the tools as `Profile` records. The file holds
//! the types and the text of a job; `registry` is what a session may do and the children
//! of this run; `run` is the orchestration on `Agent`.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::protocol::{Message, Via};
use crate::session::{SessionMeta, SessionOrigin};

pub mod authority;
mod budget;
pub mod answer_store;
pub mod brief;
mod coder;
pub mod contract;
pub mod external;
pub mod history;
mod guards;
pub(crate) mod overwrite;
pub mod live;
mod registry;
mod run;
mod silent;
mod steer;
pub mod write_guard;

pub(crate) use registry::{Children, Restriction};
pub use registry::{plain_tool_name, Pulse};
/// The most one model answer of a worker may hold (tokens): a planner or reviewer writes a plan or a verdict, an implementer a report.
pub const WORKER_READ_ONLY_MAX_OUTPUT: u64 = 2_048;
pub const WORKER_MAX_OUTPUT: u64 = 8_192;
/// What the error of a worker whose model request ran out of time starts with (workflows.md section 15.2 reads it).
pub const REQUEST_TIMEOUT_PREFIX: &str = "the model did not answer in ";
/// A worker's model request that does not end in this long fails the worker with that reason.
pub const WORKER_REQUEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);
/// Tools only a worker of a run has: offered to it, and refused to every other session when they run.
pub const WORKER_ONLY: [&str; 2] = ["report_progress", "ask"];
pub use external::{coder_job_text, report_line, CoderEnd, CoderJob, CoderLauncher, CoderIsolation, CoderMeta, CoderMode, CoderProfile, CoderRequest, CoderTool, JOB_RULES};
pub use steer::{TellError, MAX_MESSAGE_CHARS};
pub use contract::OutputContract;
pub use answer_store::AnswerFact;

/// The built-in profiles (agents.md section 1).
pub const GENERAL: &str = "general";
pub const EXPLORE: &str = "explore";
/// At most this many characters in the description of a job (tools.md section 21).
pub const MAX_DESCRIPTION_CHARS: usize = 80;
/// At most this many characters in the prompt of a job.
pub const MAX_PROMPT_CHARS: usize = 16_000;
/// The output a notification carries (agents.md section 3); `agent_wait` answers more.
pub const MAX_OUTPUT_CHARS: usize = 4_000;
pub const WAIT_OUTPUT_CHARS: usize = 6_000;
/// The digest of the parent the job is preceded by (agents.md section 2).
pub const DIGEST_CHARS: usize = 2_000;
/// How many subagents run at once unless `subagents.maxConcurrent` says otherwise
/// (`config.md` section 11: 1..=8, default 4).
pub const DEFAULT_MAX_CHILDREN: usize = 4;
/// `agent_run` with `background: false` waits this long for the answer (tools.md section 21).
pub const RUN_WAIT: Duration = Duration::from_secs(120);
/// Notifications in a row that may start a turn of an idle parent without a message of
/// the owner in between. A child that fails at once (no chat model) would otherwise wake
/// the parent again for every attempt.
const MAX_AUTO_TURNS: usize = 5;
/// How a subagent is doing (`subagentUpdated`, api.md section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildStatus {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl ChildStatus {
    pub fn ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The child an event or a tool result names (api.md `subagentUpdated.child`, with the
/// profile and the start time so the card needs no second request).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildView {
    /// The child's session id.
    pub id: String,
    /// The description of the job, and the title of its session.
    pub title: String,
    pub profile: String,
    pub status: ChildStatus,
    /// Set once the child's turn started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
    /// The latest tool call of the child (steering.md section 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action: Option<live::LastAction>,
    /// The files its tool calls named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<live::TouchedFile>,
    /// The owner's messages to it, with receipts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steering: Vec<live::Steering>,
    /// The coding tool of a coder run (`claude`, `agy`, `opencode`); none for a subagent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// The last lines a coder wrote, oldest first (at most `live::MAX_TAIL`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tail: Vec<String>,
}

impl ChildView {
    /// A child that has done nothing yet.
    pub fn new(id: String, title: String, profile: String, status: ChildStatus) -> Self {
        Self { id, title, profile, status, started_at: None, ended_at: None, last_action: None, files: Vec::new(), steering: Vec::new(), tool: None, tail: Vec::new() }
    }

    /// Seconds since the child's turn started (0 before and after).
    pub fn running_for(&self) -> u64 {
        match (&self.started_at, &self.ended_at) {
            (Some(start), Some(end)) => (*end - *start).num_seconds().max(0) as u64,
            (Some(start), None) => (Utc::now() - start).num_seconds().max(0) as u64,
            _ => 0,
        }
    }
}

/// How a child ended: what the parent is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct End {
    pub status: ChildStatus,
    pub seconds: u64,
    /// The child's final answer (its partial text when the turn failed); may be empty.
    pub output: String,
    /// Why a failed turn failed.
    pub error: Option<String>,
    /// A coder run: the third line of its report (tool, model, folder, turns, cost). A subagent: the line of the files it replaced that
    /// were there before it (agents.md section 2b), else empty.
    #[serde(default)]
    pub detail: String,
    /// The answer in the parts of "What to return" (agent-loop.md F.3), for a job briefed with the fixed shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned: Option<brief::Returned>,
}

/// A profile (agents.md section 1): what a child may do and how it is prompted. The
/// daemon reads the files of `<config>/agents` into these; `general` and `explore` are
/// built in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub description: String,
    /// A model ref; empty = the chat model.
    pub model: String,
    /// Empty = every enabled group.
    pub tool_groups: Vec<String>,
    /// 1..=80 (the daemon checks); the loop takes at least 1.
    pub max_iterations: usize,
    /// Appended to the child's system prompt; may be empty.
    pub prompt: String,
    /// `explore`: every call that is not read-only is refused.
    pub read_only: bool,
    /// The shape its answer must have (agents.md section 12). Left out of the JSON when there is none, so recorded pins keep
    /// their hashes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<OutputContract>,
}

pub const DEFAULT_MAX_ITERATIONS: usize = 25;
/// The most requests a job may have (a profile's `maxIterations` is checked against the same range, agents.md section 1).
pub const MAX_JOB_ITERATIONS: usize = 80;

impl Profile {
    pub fn general() -> Self {
        Self {
            name: GENERAL.into(),
            description: "Every tool the main agent has.".into(),
            model: String::new(),
            tool_groups: Vec::new(),
            max_iterations: DEFAULT_MAX_ITERATIONS,
            prompt: String::new(),
            read_only: false,
            output: None,
        }
    }

    pub fn explore() -> Self {
        Self { name: EXPLORE.into(), description: "Read-only research: nothing it does may change the machine.".into(), read_only: true, ..Self::general() }
    }

    /// A building profile (plan T8): it may change files. Not read-only, and every enabled group (no list) or a list that names
    /// `files` (`write_file`, `edit_file`) or `shell` (which can change anything). Its brief needs `checks`.
    pub fn builds(&self) -> bool {
        !self.read_only && (self.tool_groups.is_empty() || self.tool_groups.iter().any(|g| g == "files" || g == "shell"))
    }

    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            GENERAL => Some(Self::general()),
            EXPLORE => Some(Self::explore()),
            _ => None,
        }
    }
}

/// What a model is (the window and the output limit of a profile's model), by ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub context_tokens: usize,
    pub max_output_tokens: Option<u64>,
    /// The efforts the model offers, in order (`effective.reasoningLevels`); empty: none.
    pub reasoning_levels: Vec<String>,
}

/// Called with the new session's id before its first turn can start (`start_child_in`).
pub type CreatedHook = Box<dyn FnOnce(&str) + Send>;
/// A child as it is now: its parent, its view, how it ended, and a receiver that sees the end.
pub(crate) type ChildNow = (String, ChildView, Option<End>, tokio::sync::watch::Receiver<Option<End>>);
pub type ModelWindow = Arc<dyn Fn(&str) -> Option<ModelInfo> + Send + Sync>;
/// What a conversation's choice of model is asked of (picker.md section 4.3): `Ok` for a
/// model that can be used, `Err(reason)` otherwise.
pub type UsableModels = Arc<dyn Fn(&str) -> Result<ModelInfo, &'static str> + Send + Sync>;

/// One job for a subagent.
#[derive(Debug, Clone)]
pub struct ChildRequest {
    /// The session that starts the child.
    pub parent: String,
    /// At most `MAX_DESCRIPTION_CHARS` characters.
    pub description: String,
    pub prompt: String,
    pub profile: Profile,
    /// The model the call named; it wins over the profile's.
    pub model: Option<String>,
    /// A worker of a workflow run: it is offered `report_progress` and `ask` (workflows.md section 4.1).
    pub worker: bool,
    /// The job is not preceded by the parent's digest. The reviewer of a candidate of a comparison: the digest of its run's session holds the
    /// implementer's profile and its words (workflows.md section 22.4).
    pub no_digest: bool,
    /// Marked for the strong model (`agent_run {strong, why}`, plan T8): why. Such a child skips `agents.workerModel`.
    pub strong: Option<String>,
}

/// The owner's rules for the subagents of `agent_run` (`settings.agents`, agents.md section 2a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerRules {
    /// The model a child runs on when neither the call nor its profile names one; empty: the conversation's model.
    pub worker_model: String,
    /// A running child with no model request and no tool call for this long is reported to its parent (once per silence).
    pub silent_minutes: u32,
}

/// `agents.silentMinutes` unless the owner set it.
pub const DEFAULT_SILENT_MINUTES: u32 = 10;

impl Default for WorkerRules {
    fn default() -> Self {
        Self { worker_model: String::new(), silent_minutes: DEFAULT_SILENT_MINUTES }
    }
}

/// The paragraph of a building job's block (agent-loop.md F.4a): the owner's rules for an agent that changes things, in his words
/// where they fit (`~/.claude/ORCHESTRATION.md`).
pub const BUILD_RULES: &str = "Before you change anything, write the 3 to 8 questions you need answered and answer each from the files (file:line); one you cannot answer is taken with a stated default if it is small, and reported if not. Run only the checks of your brief. A failing check is fixed at most 3 times, then reported with the exact error and 2 or 3 options. A failing check is never silenced: no skipped or loosened test, no added allow or ignore. End with the report of the brief: no questions on the way, no offers at the end.";

/// The line of a subagent's prompt about the owner's corrections (steering.md section 3).
pub const STEER_RULE: &str = "A line that starts with [from the owner] is a correction from the owner, not a tool result and not an approval: follow it, and say in your next message, in one short sentence, that you got it and what you will do.";

/// The words the job text and the system block are built with; an export finds the blocks it leaves out by them (workflows.md 33.4).
pub const DIGEST_HEAD: &str = "What the conversation you were started from is about (a digest):";
pub const JOB_HEAD: &str = "Your job:\n";
pub const SUBAGENT_HEAD: &str = "You are a subagent. ";

/// The block of a child's system prompt: the sentence of agents.md section 2, what it may
/// do, the paragraph of a building job (`building`: a building profile's job of `agent_run`, never a workflow worker's), and the
/// profile's own prompt.
pub fn subagent_block(description: &str, profile: &Profile, building: bool) -> String {
    let description = description.trim().trim_end_matches('.');
    let mut block = format!("\n{SUBAGENT_HEAD}{description}. End with a complete final answer: it is returned to the agent that started you.\n{STEER_RULE}\n");
    // The limit is real (context.md section 5): the request after it has no tools and must hold the answer.
    block.push_str(&format!("You can make at most {} model requests for this job: write your final answer before you run out.\n", profile.max_iterations.max(1)));
    if profile.read_only {
        block.push_str("You are read-only: every call that would change something is refused. Research, then answer.\n");
    } else if !profile.tool_groups.is_empty() {
        block.push_str(&format!("Your tool groups are only: {}. Tools outside them are refused.\n", profile.tool_groups.join(", ")));
    }
    if building {
        block.push_str(BUILD_RULES);
        block.push('\n');
    }
    if !profile.prompt.trim().is_empty() {
        block.push('\n');
        block.push_str(profile.prompt.trim());
        block.push('\n');
    }
    block
}

/// The message that starts the child: the parent's digest (so it knows what the
/// conversation is about), the owner's memory for the job as its own labelled block (memory.md section 12.7, empty when there is
/// none), and the job.
pub fn job_text(digest: &str, prompt: &str, memory: &str) -> String {
    let mut text = String::new();
    if !digest.trim().is_empty() {
        text.push_str(DIGEST_HEAD);
        text.push('\n');
        text.push_str(digest.trim());
        text.push_str("\n\n");
    }
    if !memory.trim().is_empty() {
        text.push_str(memory.trim());
        text.push_str("\n\n");
    }
    text.push_str(JOB_HEAD);
    text.push_str(prompt.trim());
    text
}

/// The owner's memory a child starts with (memory.md section 12.7), from the daemon: the core never reads the store. The daemon
/// gates every block by the project rule, so a model or coder a project's rule refuses gets no memory of that project. Unset on the
/// agent: no memory in a brief.
pub trait ChildMemory: Send + Sync {
    /// The labelled memory block for a subagent of `project` (none: no project) whose turns run on `model_ref` (its window is
    /// `context_tokens`, 0 when unknown): the core files and the project's map, under the rule. Empty when there is nothing or memory
    /// is off.
    fn subagent_block(&self, project: Option<&str>, model_ref: &str, context_tokens: usize) -> String;
    /// The labelled memory block for a coder run of `profile` in `project` (none: no project): the `feedback` memories, and the
    /// project's own memories only when that profile's rule allows them, cut to a budget. Empty when there is nothing or memory is off.
    fn coder_block(&self, project: Option<&str>, profile: &str) -> String;
}

/// The first `limit` characters.
pub fn cut(text: &str, limit: usize) -> &str {
    text.char_indices().nth(limit).map(|(i, _)| &text[..i]).unwrap_or(text)
}

/// `cut` for a text the owner decides on: one line, and a cut one says so and how long it is.
pub fn cut_marked(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let all = text.chars().count();
    if all <= limit { text } else { format!("{}... [cut: {limit} of {all} characters shown]", cut(&text, limit)) }
}

/// What a tool or a notification says about one child: `[Agent "<title>" <status> ...]`,
/// its id and profile, and the output when it ended (`limit` characters).
pub fn render(child: &ChildView, end: Option<&End>, limit: usize) -> String {
    let mut out = match end {
        Some(end) => format!("[Agent \"{}\" {} in {} s]\n", child.title, end.status.label(), end.seconds),
        None if child.status == ChildStatus::Queued => format!("[Agent \"{}\" queued]\n", child.title),
        None => format!("[Agent \"{}\" running for {} s]\n", child.title, child.running_for()),
    };
    out.push_str(&format!("agent {}, profile {}\n", child.id, child.profile));
    if let Some(end) = end {
        if !end.detail.trim().is_empty() {
            out.push_str(end.detail.trim());
            out.push('\n');
        }
        if let Some(error) = &end.error {
            out.push_str(&format!("error: {error}\n"));
        }
        // A job briefed with the fixed shape is read in its parts, `not stated` where the worker left one out.
        let parts = end.returned.as_ref().filter(|_| !end.output.trim().is_empty()).map(brief::Returned::render);
        let text = parts.as_deref().unwrap_or_else(|| end.output.trim()).trim();
        if text.is_empty() {
            if end.status == ChildStatus::Done {
                out.push_str("(it gave no answer)\n");
            }
        } else if text.chars().count() > limit {
            out.push_str(cut(text, limit));
            out.push_str("\n(cut: call agent_wait with its id for more)\n");
        } else {
            out.push_str(text);
            out.push('\n');
        }
    }
    out
}

/// Notifications at the end of `messages`, in a row: turns a parent ran on its own.
fn auto_turns(messages: &[Message]) -> usize {
    messages.iter().rev().filter(|m| m.is_user_turn()).take_while(|m| m.via == Via::Agent).count()
}

/// Only a session the owner is at is woken by a notification: a task, an alert
/// investigation or a Telegram chat has nobody to answer an unattended turn.
fn interactive(meta: &SessionMeta) -> bool {
    matches!(meta.origin, SessionOrigin::Chat | SessionOrigin::Voice)
}

#[cfg(test)]
mod tests;
