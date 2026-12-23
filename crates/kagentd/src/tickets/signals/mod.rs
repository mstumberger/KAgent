//! What a ticket tells the owner by itself (tickets.md section 15): signals that a ticket went off, proposals to change priorities
//! and the plan, and what an owner's edit may start (`issues.onChange`). All of it is computed from facts (state, times, history,
//! priority, links, the desk's phase, the mtime of a file inside the project), costs no model call, is bounded, and is said once.
//! Text of a ticket is data: it is matched for nothing here except the names of files, which are only looked at inside the project.

mod answer;
pub mod change;
mod facts;
pub mod http;
pub mod settings;
mod record;
pub mod worker;
pub mod worker_scope;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_change;
#[cfg(test)]
mod tests_source;
#[cfg(test)]
mod tests_worker;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::{State, Ticket};

pub const MAX_SIGNALS: usize = 100;
pub const MAX_PER_TICKET: usize = 4;
pub const MAX_PROPOSALS: usize = 20;
pub const MAX_TICKETS: usize = 500;
pub const MAX_PATHS: usize = 10;
pub const STALE_DAYS: i64 = 7;
pub const REOPENED_DAYS: i64 = 7;
/// Plans `do` may start in one hour, in all.
pub const DO_PER_HOUR: usize = 3;
/// The most time the looks at files of one answer take.
pub const FILE_BUDGET: std::time::Duration = std::time::Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Stale,
    Reopened,
    Files,
    Plan,
}

impl SignalKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Stale => "stale",
            Self::Reopened => "reopened",
            Self::Files => "files",
            Self::Plan => "plan",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal {
    /// `<key>:<kind>:<the fact's time>`: the same fact is the same id, a new fact a new one.
    pub id: String,
    pub key: String,
    pub kind: SignalKind,
    /// Fixed words and numbers, never a title or a line of the ticket's text.
    pub what: String,
    pub at: DateTime<Utc>,
    /// True the first time the owner's window is told.
    pub new: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalKind {
    Priority,
    Plan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: String,
    pub key: String,
    pub kind: ProposalKind,
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub signals: Vec<Signal>,
    pub proposals: Vec<Proposal>,
    /// The live signals of the workers of tickets (tickets.md section 15.1): not said once, not written down.
    pub worker_signals: Vec<worker::WorkerSignal>,
    /// A cap or the time limit cut the answer.
    pub truncated: bool,
    /// The record of what was said once cannot be read: nothing new is announced and `do` starts nothing (the page says so).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub record_broken: bool,
}

/// The one look at the files that may run: taken by `compare_exchange`, given back when dropped (also when the thread that holds it
/// was given up by the route's time limit and ends later).
pub(crate) struct Look<'a>(&'a std::sync::atomic::AtomicBool);

impl<'a> Look<'a> {
    pub(crate) fn take(flag: &'a std::sync::atomic::AtomicBool) -> Option<Self> {
        use std::sync::atomic::Ordering;
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| Self(flag))
    }
}

impl Drop for Look<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// A ticket that is not closed.
pub(crate) fn open(t: &Ticket) -> bool {
    !matches!(t.state, State::Done | State::Dropped)
}
