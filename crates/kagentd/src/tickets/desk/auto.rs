//! What a move to `todo` may start (factory.md section 12, security work): the rules, pure. `queue.rs` keeps what was allowed, `pump.rs`
//! starts it and asks these rules again just before.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::queue::{Item, ItemState};
use super::store::{Entry, Phase};
use super::why::{obstacles, Obstacle};
use crate::tickets::signals::settings::same_folder;
use crate::tickets::{Mover, Priority, State, Ticket};

/// One project in `desk.auto`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoProject {
    /// The owner's move of a ready ticket to `todo` starts its plan.
    pub on: bool,
}

/// Is the start switched on for this project? The Inbox has no folder: never. When two spellings of a folder disagree, off wins.
pub fn is_on(auto: &BTreeMap<String, AutoProject>, project: Option<&str>) -> bool {
    let Some(project) = project else { return false };
    let mut of_it = auto.iter().filter(|(k, _)| same_folder(k, project)).map(|(_, a)| a.on).peekable();
    of_it.peek().is_some() && of_it.all(|on| on)
}

/// What a saved change asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Nothing,
    /// It would start, but its text came from outside: the ticket says so and waits for the Plan button.
    Outside,
    Queue,
}

/// `old`: the state before the change; `None` for a new ticket.
pub fn want(mover: Mover, old: Option<State>, t: &Ticket, on: bool) -> Want {
    if !mover.may_start() || t.state != State::Todo || old == Some(State::Todo) {
        return Want::Nothing;
    }
    match obstacles(t, on).as_slice() {
        [] => Want::Queue,
        [Obstacle::Outside] => Want::Outside,
        _ => Want::Nothing,
    }
}

/// What the desk knows of a ticket when its record is looked at again.
pub struct Now<'a> {
    pub ticket: Option<&'a Ticket>,
    pub on: bool,
    pub entry: &'a Entry,
    /// A plan (or a research report) waits and is still of the ticket as it is.
    pub plan_waits: bool,
    pub brief_hash: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// The record is not true any more: it goes, without a word.
    Gone,
    /// It goes, and the ticket says why.
    Drop(String),
    /// The ticket is not the one the owner moved: it waits for his look.
    Changed,
    /// It may start, as far as the ticket goes.
    Ok,
}

pub const PROJECT_OFF: &str = "Not planned: starting a plan by a move is switched off for this project.";
pub const OUTSIDE: &str = "Not planned by the move: its text came from outside KAgent. Read it, then click Plan.";
pub const CHANGED: &str = "Not planned: the ticket changed after you moved it to todo. Look at it, then click Start or Plan.";

/// A record against the ticket and the settings as they are now: asked on every pass and once more under the desk's lock.
pub fn check(item: &Item, now: &Now) -> Check {
    let Some(t) = now.ticket else { return Check::Gone };
    if !item.mover.may_start() || t.state != State::Todo || now.entry.round != item.round || matches!(now.entry.phase, Phase::Planning | Phase::Building) {
        return Check::Gone;
    }
    let against = obstacles(t, now.on);
    if against.contains(&Obstacle::ProjectOff) {
        return Check::Drop(PROJECT_OFF.into());
    }
    if against.contains(&Obstacle::Outside) {
        return Check::Drop(OUTSIDE.into());
    }
    if now.plan_waits {
        return Check::Drop(format!("Plan {} waits for your Go: nothing new was started.", now.entry.round));
    }
    if item.state == ItemState::Held || now.brief_hash != item.brief_hash || !against.is_empty() {
        return Check::Changed;
    }
    Check::Ok
}

/// The place of a priority in the queue: urgent, high, then the rest as it came.
pub fn rank(p: Priority) -> u8 {
    match p {
        Priority::Urgent => 0,
        Priority::High => 1,
        _ => 2,
    }
}
