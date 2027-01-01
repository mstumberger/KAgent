//! Tickets (tickets.md): a project's list of work, kept per project in `<data>/tickets/<id>.json`. The types
//! and limits are here; `store.rs` is the files, `ops.rs` the changes and their history, `http.rs` the routes,
//! `tool.rs` the tool of the agent.

pub mod http;
mod interview;
mod align;
pub mod context;
pub mod conversation;
pub mod desk;
pub mod jira;
pub mod kind;
pub mod out_of_inbox;
pub mod mover;
mod ops;
pub mod outcome;
pub mod resolve;
pub mod signals;
mod tool_add;
mod tool_conv;
mod tool_left_out;
pub mod related;
mod store;
pub mod tool;
pub mod voice;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_align;
#[cfg(test)]
mod tests_related;
#[cfg(test)]
mod tests_conv;
#[cfg(test)]
mod tests_check;
#[cfg(test)]
mod tests_interview;
#[cfg(test)]
mod tests_kind;
#[cfg(test)]
mod tests_callers;
#[cfg(test)]
mod tests_move;
#[cfg(test)]
mod tests_left_out;
#[cfg(test)]
mod tests_mover;
#[cfg(test)]
mod tests_tool;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{DateTime, Utc};
use kagent_core::agent::Agent;
use kagent_core::protocol::AgentEvent;
use serde::{Deserialize, Deserializer, Serialize};
use tokio::sync::broadcast;

pub use kind::{Kind, Missing};
pub use mover::Mover;
pub use ops::{Create, Filter, Update};

pub const MAX_TITLE: usize = 200;
pub const MAX_DESCRIPTION: usize = 20_000;
pub const MAX_TICKETS: usize = 500;
pub const MAX_LABELS: usize = 20;
pub const MAX_LABEL: usize = 40;
pub const MAX_DONE_WHEN: usize = 20;
pub const MAX_DONE_WHEN_LINE: usize = 300;
pub const MAX_LINKS: usize = 50;
pub const MAX_LINK_VALUE: usize = 500;
pub const MAX_NOTES: usize = 200;
pub const MAX_NOTE: usize = 2_000;
pub const MAX_HISTORY: usize = 200;
pub const MAX_MARKS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Backlog,
    Todo,
    InProgress,
    InReview,
    Done,
    Dropped,
}

impl State {
    pub const ALL: [State; 6] = [Self::Backlog, Self::Todo, Self::InProgress, Self::InReview, Self::Done, Self::Dropped];

    pub fn word(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Todo => "todo",
            Self::InProgress => "in_progress",
            Self::InReview => "in_review",
            Self::Done => "done",
            Self::Dropped => "dropped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
    Urgent,
}

impl Priority {
    pub fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Conversation,
    Commit,
    Range,
    Url,
    /// The key of a ticket of the same project that this one blocks (tickets.md section 12).
    Blocks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Link {
    pub kind: LinkKind,
    pub value: String,
    #[serde(default)]
    pub label: String,
}

/// Who made a change: the owner (the API, the window, his voice) or the agent (the tool).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Owner,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub at: DateTime<Utc>,
    pub by: By,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub at: DateTime<Utc>,
    pub by: By,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub key: String,
    /// The folder of the project; `None` for the Inbox.
    #[serde(default)]
    pub project: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub state: State,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub links: Vec<Link>,
    /// `None` or `"owner"`: a workflow worker is for a later stage.
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub done_when: Vec<String>,
    /// `None`: a legacy ticket (made before kinds, or by a caller that names none): never judged, always ready (factory.md section 3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// Computed by the store on every read and write (factory.md section 3.2); a value in a file is overwritten.
    #[serde(default)]
    pub ready: bool,
    /// The owner's last words before the request, attached by the daemon, never taken from a model (factory.md section 3.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<context::Context>,
    /// The text came from outside KAgent (a captured page): fenced as untrusted in a brief, and never started by a move (factory.md section
    /// 12.3). Set by the daemon only; gone when the owner says in the window that the text is his (`textIsMine`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_text: bool,
    /// A Paired device made this ticket or rewrote its title, description or done-when (factory.md section 12.11). Set by the daemon only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_phone: bool,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub history: Vec<Entry>,
    /// Marks of changes in linked tickets that the owner has not aligned yet (section 12); left out while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub out_of_line: Vec<Mark>,
    /// The ticket's Jira issue (tickets.md section 16.2): written by the owner's mirror routes only, never read from a body; left out while none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jira: Option<jira::record::Record>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    State,
    Scope,
    Blocking,
}

impl MarkKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Scope => "scope",
            Self::Blocking => "blocking",
        }
    }
}

/// "A ticket this one is linked to changed" (tickets.md section 12). Made by the daemon on a change, resolved only by the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mark {
    /// `<source key>:<kind>`.
    pub id: String,
    pub source: String,
    pub kind: MarkKind,
    pub what: String,
    pub at: DateTime<Utc>,
}

/// One project in `GET /api/tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub id: String,
    pub path: Option<String>,
    pub name: String,
    pub prefix: String,
    pub count: usize,
    /// A move to todo starts a plan here (factory.md section 12.11): filled by the window's list only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_start: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketError {
    /// 400.
    Invalid(String),
    /// 404.
    NotFound(String),
    /// 409.
    Limit(String),
    /// 500.
    Failed(String),
    /// 400 `not_ready`: a ticket of a kind that is not ready; the missing items and their words, one per line (factory.md 3.3).
    NotReady { missing: Vec<Missing>, text: String },
}

impl TicketError {
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(m) | Self::NotFound(m) | Self::Limit(m) | Self::Failed(m) => m,
            Self::NotReady { text, .. } => text,
        }
    }
}

pub(crate) fn invalid(m: impl Into<String>) -> TicketError {
    TicketError::Invalid(m.into())
}

/// A field that may be given as `null` to clear it: `Some(None)` is null, `None` is absent.
pub(crate) fn nullable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// The tickets of this daemon.
pub struct Tickets {
    dir: PathBuf,
    events: broadcast::Sender<AgentEvent>,
    /// Serializes every change (and the read before it).
    lock: Mutex<()>,
    /// One move out of the Inbox at a time.
    move_lock: Mutex<()>,
    /// The Inbox file cannot be written (a test of a move that fails half way).
    #[cfg(test)]
    pub(crate) inbox_refuses: std::sync::atomic::AtomicBool,
    conversation: OnceLock<Arc<dyn conversation::Conversation>>,
    /// The registry of the projects, for the names the tool takes (factory.md section 3.4).
    projects: OnceLock<Arc<crate::projects::Registry>>,
    /// What a ticket of another project may copy of a conversation (routes.md section 12.11), for the voice interview.
    rules: OnceLock<Arc<kagent_core::content_rule::ContentRules>>,
    /// The desk a ready ticket of a work kind is handed to (factory.md section 5.1); none in a test of the store.
    desk: OnceLock<std::sync::Weak<desk::Desk>>,
    /// The session review the tool's `review` starts (factory.md section 9.6); none in a test of the store.
    review: OnceLock<std::sync::Weak<crate::review::Review>>,
    /// The self queue the tool's `plan_todo` asks (factory.md section 10.5); none in a test of the store.
    self_queue: OnceLock<std::sync::Weak<crate::self_queue::SelfQueue>>,
    /// Where the live record of each running worker comes from (tickets.md section 15.1); none in a test of the store.
    workers: OnceLock<Arc<dyn signals::worker_scope::WorkerSource>>,
    /// The one look at the files of the signals that may run (tickets.md section 15).
    files_look: std::sync::atomic::AtomicBool,
    /// The tickets a Jira mirror request runs for now (tickets.md section 16.3 step 5).
    jira_busy: jira::Busy,
}

impl Tickets {
    pub fn new(dir: impl Into<PathBuf>, events: broadcast::Sender<AgentEvent>) -> Arc<Self> {
        Arc::new(Self { dir: dir.into(), events, lock: Mutex::new(()), move_lock: Mutex::new(()), #[cfg(test)] inbox_refuses: Default::default(), conversation: OnceLock::new(), projects: OnceLock::new(), rules: OnceLock::new(), desk: OnceLock::new(), review: OnceLock::new(), self_queue: OnceLock::new(), workers: OnceLock::new(), files_look: std::sync::atomic::AtomicBool::new(false), jira_busy: Default::default() })
    }

    /// The agent whose sessions' folders and messages the tool reads.
    pub fn attach(&self, agent: &Arc<Agent>) {
        let _ = self.conversation.set(Arc::new(conversation::OfAgent(Arc::downgrade(agent))));
    }

    /// Another source of the conversation (a test's).
    #[cfg(test)]
    pub(crate) fn attach_conversation(&self, c: Arc<dyn conversation::Conversation>) {
        let _ = self.conversation.set(c);
    }

    pub(crate) fn conversation(&self) -> Option<&Arc<dyn conversation::Conversation>> {
        self.conversation.get()
    }

    /// The workers whose live record the signals of section 15.1 read.
    pub fn attach_workers(&self, source: Arc<dyn signals::worker_scope::WorkerSource>) {
        let _ = self.workers.set(source);
    }

    /// The registry whose names the tool resolves.
    pub fn attach_projects(&self, registry: Arc<crate::projects::Registry>) {
        let _ = self.projects.set(registry);
    }

    pub(crate) fn projects(&self) -> Option<&Arc<crate::projects::Registry>> {
        self.projects.get()
    }

    /// The session review the tool's `review` action starts.
    pub fn attach_review(&self, review: &Arc<crate::review::Review>) {
        let _ = self.review.set(Arc::downgrade(review));
    }

    pub(crate) fn review(&self) -> Option<Arc<crate::review::Review>> {
        self.review.get().and_then(std::sync::Weak::upgrade)
    }

    /// The self queue the tool's `plan_todo` action asks.
    pub fn attach_self_queue(&self, q: &Arc<crate::self_queue::SelfQueue>) {
        let _ = self.self_queue.set(Arc::downgrade(q));
    }

    pub(crate) fn self_queue(&self) -> Option<Arc<crate::self_queue::SelfQueue>> {
        self.self_queue.get().and_then(std::sync::Weak::upgrade)
    }

    /// The project rules the voice interview applies to the piece of the conversation it copies (factory.md section 4.5).
    pub fn attach_rules(&self, rules: Arc<kagent_core::content_rule::ContentRules>) {
        let _ = self.rules.set(rules);
    }

    pub(crate) fn rules(&self) -> Option<&Arc<kagent_core::content_rule::ContentRules>> {
        self.rules.get()
    }

    /// An event of the desk or the store to every window.
    pub(super) fn tell(&self, event: AgentEvent) {
        let _ = self.events.send(event);
    }

    fn announce(&self, key: &str, project: Option<&str>, removed: bool) {
        self.tell(AgentEvent::TicketChanged { key: key.into(), project: project.map(str::to_string), removed });
    }
}
