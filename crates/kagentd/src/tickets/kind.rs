//! The kind of a ticket and what makes it ready (factory.md section 3). `ready` is computed here, never input.

use serde::{Deserialize, Serialize};

use super::{State, Ticket, TicketError};

/// The registry name of KAgent's own project: the only project a `self` ticket may name.
pub const SELF_PROJECT: &str = "KAgent";
/// The label a `self` ticket carries.
pub const SELF_LABEL: &str = "self";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A reminder for the owner, no work: needs a title only.
    Note,
    /// Code or docs in a project.
    Project,
    /// Work on this computer.
    Machine,
    /// KAgent changing itself.
    #[serde(rename = "self")]
    SelfWork,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Project => "project",
            Self::Machine => "machine",
            Self::SelfWork => "self",
        }
    }

    fn needs_project(self) -> bool {
        matches!(self, Self::Project | Self::SelfWork)
    }
}

/// One thing a ticket still lacks to be ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Project,
    DoneWhen,
}

impl Missing {
    /// The name the API gives the item.
    pub fn item(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::DoneWhen => "doneWhen",
        }
    }

    /// The question for the owner when the caller knows no more than this.
    pub fn question(self) -> &'static str {
        match self {
            Self::Project => "which project is it for?",
            Self::DoneWhen => "how will we know it worked? Give at least one line (done_when).",
        }
    }
}

/// What a ticket of `kind` with this project and these done-when lines still lacks; nothing for no kind (a legacy ticket) and a note.
pub fn missing(kind: Option<Kind>, has_project: bool, done_when: &[String]) -> Vec<Missing> {
    let Some(kind) = kind.filter(|k| *k != Kind::Note) else { return Vec::new() };
    let mut out = Vec::new();
    if kind.needs_project() && !has_project {
        out.push(Missing::Project);
    }
    if done_when.iter().all(|l| l.trim().is_empty()) {
        out.push(Missing::DoneWhen);
    }
    out
}

impl Ticket {
    /// Whether the owner was the last to write `doneWhen`, by the history; one that was cut and does not say is no.
    pub fn done_when_is_owners(&self) -> bool {
        let last = self.history.iter().rev().find(|e| e.what == "doneWhen");
        last.or_else(|| self.history.first().filter(|e| e.what == "created")).is_some_and(|e| e.by == super::By::Owner)
    }

    /// Who wrote the title or description, when it was not the owner in his own window or voice: for a brief (factory.md section 12.11).
    pub fn text_from(&self) -> Option<&'static str> {
        if self.from_phone {
            return Some("made or rewritten on a paired phone");
        }
        let made = self.history.first().is_some_and(|e| e.what == "created" && e.by == super::By::Agent);
        let rewritten = self.history.iter().any(|e| e.by == super::By::Agent && (e.what == "title" || e.what == "description"));
        (made || rewritten).then_some("written by a model")
    }

    pub fn missing(&self) -> Vec<Missing> {
        missing(self.kind, self.project.is_some(), &self.done_when)
    }

    /// Recompute `ready` from the fields (a legacy ticket and a note are always ready).
    pub(super) fn refresh_ready(&mut self) {
        self.ready = self.missing().is_empty();
    }
}

/// `[{item, question}]` for the API (`missing` of a ticket and the answer of the check, factory.md section 8.3).
pub fn missing_json(missing: &[Missing]) -> serde_json::Value {
    missing.iter().map(|m| serde_json::json!({"item": m.item(), "question": m.question()})).collect()
}

/// The refusal for these missing items: one line each, and nothing stored.
pub fn not_ready(missing: &[Missing]) -> TicketError {
    let lines: Vec<String> = missing.iter().map(|m| format!("- {}", m.question())).collect();
    TicketError::NotReady { missing: missing.to_vec(), text: format!("the ticket is not ready:\n{}", lines.join("\n")) }
}

/// A change into one of these states needs a ready ticket.
pub fn is_active(s: State) -> bool {
    matches!(s, State::Todo | State::InProgress | State::InReview)
}
