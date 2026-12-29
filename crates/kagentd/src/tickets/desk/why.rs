//! Why a ticket does not start, and what the desk does with it now (factory.md section 12.11). The rules of a move are listed once here:
//! `auto::want` and `auto::check` ask `obstacles`, and so does the view. What holds a waiting record is asked of the pump's own functions.
//! It only explains: it starts and changes nothing.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::auto::{self, AutoProject};
use super::queue::{Data, ItemState};
use super::{store::Phase, Desk, Entry};
use crate::tickets::{Kind, State, Ticket};

pub const NO_KIND: &str = "No kind: will not start.";
pub const NOTE: &str = "A note: a reminder for you, nothing starts for it.";
pub const INBOX: &str = "In the Inbox: a move starts a plan only in a project.";
pub const NOT_MOVED: &str = "Not started: it got to To do without your move in this window (a phone, KAgent or an agent moved it, or it was there before the switch was on). Click Start.";
pub const ON_PHONE: &str = "Not started: the ticket was made or rewritten on a phone. Read it, then click Start.";
pub const DROPPED: &str = "Dropped at the desk: move it to the backlog and back to To do to start again.";

/// One thing that keeps the owner's move from starting a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Obstacle {
    NoKind,
    Note,
    Inbox,
    NotReady,
    ProjectOff,
    Outside,
}

impl Obstacle {
    pub fn words(self, t: &Ticket) -> String {
        match self {
            Self::NoKind => NO_KIND.into(),
            Self::Note => NOTE.into(),
            Self::Inbox => INBOX.into(),
            Self::NotReady => format!("Not ready: {}", t.missing().iter().map(|m| m.question()).collect::<Vec<_>>().join(" ")),
            Self::ProjectOff => auto::PROJECT_OFF.into(),
            Self::Outside => auto::OUTSIDE.into(),
        }
    }
}

/// Everything about the ticket itself that keeps a move from starting it, the first to say first. `on`: the switch of its project.
pub fn obstacles(t: &Ticket, on: bool) -> Vec<Obstacle> {
    let mut out = Vec::new();
    match t.kind {
        None => out.push(Obstacle::NoKind),
        Some(Kind::Note) => out.push(Obstacle::Note),
        Some(_) => {}
    }
    if t.project.is_none() {
        out.push(Obstacle::Inbox);
    }
    if !t.ready {
        out.push(Obstacle::NotReady);
    }
    if !on {
        out.push(Obstacle::ProjectOff);
    }
    if t.outside_text {
        out.push(Obstacle::Outside);
    }
    out
}

/// What the card says (the words are the window's; the reason is the daemon's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    Queued,
    Planning,
    Planned,
    Building,
    Built,
    Held,
}

/// The `desk` field of a listed ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub phase: Shown,
    pub position: Option<u32>,
    pub reason: String,
    /// The pane's Start would take it (section 12.6).
    pub can_start: bool,
}

impl Summary {
    fn new(phase: Shown, reason: impl Into<String>) -> Self {
        Self { phase, position: None, reason: reason.into(), can_start: false }
    }
}

/// What is read once for a whole list.
struct Look<'a> {
    auto: BTreeMap<String, AutoProject>,
    entries: HashMap<String, Entry>,
    queue: Option<Data>,
    /// The keys that wait in the queue, in the order they start.
    order: Vec<String>,
    /// What holds every waiting record.
    hold: Option<String>,
    on: HashMap<&'a str, bool>,
    blocked: HashMap<(&'a str, Kind), Option<String>>,
    now: DateTime<Utc>,
}

impl Desk {
    /// The `desk` field of every ticket that has something to say: one read of the desk's files and the queue for the whole list.
    pub fn summaries(&self, tickets: &[Ticket]) -> HashMap<String, Summary> {
        let now = Utc::now();
        let queue = self.queue.get().map(|q| q.get());
        let by_key: HashMap<&str, &Ticket> = tickets.iter().map(|t| (t.key.as_str(), t)).collect();
        let mut waiting: Vec<_> = queue.iter().flat_map(|d| &d.items).filter(|i| i.state == ItemState::Queued).collect();
        waiting.sort_by_key(|i| (by_key.get(i.key.as_str()).map_or(u8::MAX, |t| auto::rank(t.priority)), i.at));
        let order = waiting.iter().map(|i| i.key.clone()).collect();
        let hold = self.queue.get().and_then(|q| self.all_hold(q, now)).map(|(why, _)| why);
        let entries = self.files.all().into_iter().map(|e| (e.key.clone(), e)).collect();
        let mut look = Look { auto: self.config().auto, entries, queue, order, hold, on: HashMap::new(), blocked: HashMap::new(), now };
        tickets.iter().filter_map(|t| self.summary(t, &mut look).map(|s| (t.key.clone(), s))).collect()
    }

    fn summary<'a>(&self, t: &'a Ticket, look: &mut Look<'a>) -> Option<Summary> {
        if matches!(t.state, State::Done | State::Dropped) {
            return None;
        }
        let todo = t.state == State::Todo;
        let e = look.entries.get(&t.key);
        let phase = e.map(|e| e.phase);
        match phase {
            Some(Phase::Planning) => return Some(Summary::new(Shown::Planning, "")),
            Some(Phase::Building) => return Some(Summary::new(Shown::Building, "")),
            _ => {}
        }
        let project = t.project.as_deref().unwrap_or_default();
        let on = *look.on.entry(project).or_insert_with(|| auto::is_on(&look.auto, t.project.as_deref()));
        let item = look.queue.as_ref().and_then(|d| d.items.iter().find(|i| i.key == t.key));
        if let Some(item) = item.filter(|_| todo) {
            return Some(match item.state {
                ItemState::Held => Summary { can_start: obstacles(t, on).is_empty(), ..Summary::new(Shown::Held, auto::CHANGED) },
                ItemState::Started => Summary::new(Shown::Planning, ""),
                ItemState::Queued => {
                    let why = if item.reason.is_empty() { look.hold.clone().unwrap_or_default() } else { item.reason.clone() };
                    let position = look.order.iter().position(|k| *k == t.key).map(|n| n as u32 + 1);
                    Summary { position, ..Summary::new(Shown::Queued, why) }
                }
            });
        }
        let reason = e.map(|e| e.reason.clone()).unwrap_or_default();
        match phase {
            Some(Phase::Planned) => return Some(Summary::new(Shown::Planned, reason)),
            Some(Phase::Built) => return Some(Summary::new(Shown::Built, reason)),
            _ => {}
        }
        let first = obstacles(t, on).first().copied();
        if !todo {
            // Outside todo only what a card should not hide: a ticket that can never start, and a run that failed.
            return match (phase, first) {
                (_, Some(Obstacle::NoKind)) if t.state == State::Backlog => Some(Summary::new(Shown::Held, NO_KIND)),
                (Some(Phase::Failed), _) => Some(Summary::new(Shown::Held, reason)),
                _ => None,
            };
        }
        let can_start = first.is_none();
        let why = match (phase, first) {
            (Some(Phase::Failed), _) => reason,
            (Some(Phase::Dropped), _) => DROPPED.into(),
            (_, Some(o)) => o.words(t),
            _ if !reason.is_empty() => reason,
            _ if t.from_phone => ON_PHONE.into(),
            _ => {
                let kind = t.kind.unwrap_or(Kind::Note);
                let blocked = look.blocked.entry((project, kind)).or_insert_with(|| self.blocked(t)).clone();
                blocked.or_else(|| self.own_hold(t, look.now).map(|(why, _)| why)).unwrap_or_else(|| NOT_MOVED.into())
            }
        };
        Some(Summary { can_start, ..Summary::new(Shown::Held, why) })
    }
}
