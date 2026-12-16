//! Outcomes (factory.md section 6): when work the owner waits for changes state (a plan ready or failed, a build done, failed, parked
//! or waiting for him), the daemon makes ONE message from what it recorded, writes it on the ticket, and delivers it by where the owner
//! is: an open live voice session tells it at a pause (`live/returns.rs`), else a toast, and the next live session starts with
//! "while you were away". `make.rs` writes the sentences, `watch.rs` follows the build runs.

pub mod make;
mod watch;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use kagent_core::protocol::AgentEvent;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use super::{By, Kind, Tickets, Update};

/// The outcomes kept in the file (their ids are what makes one outcome per event over restarts).
pub const KEEP: usize = 200;
/// At most this many outcomes in a "while you were away" block.
pub const AWAY_MAX: usize = 3;
/// How long the toast of an outcome stays.
pub const TOAST_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    PlanReady,
    PlanFailed,
    /// A `machine` ticket's research run brought its report, or did not (factory.md section 5.12).
    ResearchReady,
    ResearchFailed,
    BuildDone,
    BuildFailed,
    Question,
    Parked,
    /// The self queue's plans of a weekend, or of "work on your todo" (factory.md section 10.3): one for all, on no single ticket.
    SelfPlans,
}

/// The key of the self queue's outcome (it has no ticket of its own).
pub const SELF_KEY: &str = "self-queue";

/// One outcome: the event, the three sentences, and where it went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Outcome {
    /// One outcome per id, ever (factory.md section 6.1).
    pub id: String,
    pub key: String,
    pub event: Event,
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub project: Option<String>,
    /// The project's rule forbids the live model: the voice carries no content (section 6.2).
    #[serde(default)]
    pub ruled: bool,
    /// What was done, what was verified, what is open.
    pub sentences: [String; 3],
    /// The plan the outcome was made from (`plan_ready`): a spoken go is bound to it.
    #[serde(default)]
    pub plan_hash: Option<String>,
    #[serde(default)]
    pub security: bool,
    #[serde(default)]
    pub run: Option<String>,
    pub at: DateTime<Utc>,
    /// Said in a live session (its audio began), or given up for the voice.
    #[serde(default)]
    pub told: bool,
    /// Shown as a toast.
    #[serde(default)]
    pub toasted: bool,
}

/// What one live turn tells: one outcome, or the "while you were away" block.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub ids: Vec<String>,
    /// The model-worded turn (section 6.4).
    pub frame: String,
    /// The `[SAY]` sentence when the model stays silent.
    pub fixed: String,
    /// The outcome the owner's next words are about: a single outcome only.
    pub subject: Option<Outcome>,
}

pub struct Outcomes {
    tickets: Arc<Tickets>,
    events: broadcast::Sender<AgentEvent>,
    path: PathBuf,
    list: Mutex<Vec<Outcome>>,
    /// The live sessions open now (they tell outcomes; with none, an outcome is a toast).
    live: Mutex<HashSet<String>>,
    /// Outcome ids a session has sent and not yet told, by session.
    taken: Mutex<HashMap<String, String>>,
}

impl Outcomes {
    pub fn new(tickets: Arc<Tickets>, events: broadcast::Sender<AgentEvent>, path: PathBuf) -> Arc<Self> {
        let list = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Vec<Outcome>>(&b).map_err(|e| tracing::warn!("{}: {e}", path.display())).ok()).unwrap_or_default();
        Arc::new(Self { tickets, events, path, list: Mutex::new(list), live: Mutex::default(), taken: Mutex::default() })
    }

    fn save(&self, list: &[Outcome]) {
        let bytes = match serde_json::to_vec_pretty(list) {
            Ok(b) => b,
            Err(e) => return tracing::warn!("outcomes: {e}"),
        };
        if let Err(e) = kagent_core::atomic::write_with(&self.path, &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED) {
            tracing::warn!("outcomes: cannot write {}: {e}", self.path.display());
        }
    }

    fn toast(&self, o: &Outcome) {
        let _ = self.events.send(AgentEvent::Notice {
            level: "info".into(),
            text: o.text(),
            key: Some(format!("outcome:{}", o.key)),
            session_id: None,
            kind: Some("info".into()),
            action: None,
            actions: Vec::new(),
            ms: Some(TOAST_MS),
        });
    }

    /// Make an outcome: once per id. The note on the ticket always; a toast when no live session is open. False: made before.
    pub fn record(&self, mut o: Outcome) -> bool {
        let mut list = self.list.lock().unwrap();
        if list.iter().any(|x| x.id == o.id) {
            return false;
        }
        // A project whose rule allows only some models: the live voice model (no scope) gets no content (routes.md section 12).
        o.ruled = match (o.project.as_deref(), self.tickets.rules()) {
            (Some(p), Some(rules)) => !rules.may_receive(None, Some(p)),
            _ => false,
        };
        // The self queue's outcome is about many tickets, each with its plan's note already (factory.md section 10.3).
        if o.event != Event::SelfPlans {
            if let Err(e) = self.tickets.update(&o.key, Update { note: Some(format!("Outcome: {}", o.text())), ..Default::default() }, By::Agent) {
                tracing::warn!(key = %o.key, "the outcome's note was not written: {}", e.message());
            }
        }
        if self.live.lock().unwrap().is_empty() {
            self.toast(&o);
            o.toasted = true;
        }
        tracing::info!(key = %o.key, id = %o.id, "outcome made");
        list.push(o);
        let over = list.len().saturating_sub(KEEP);
        list.drain(..over);
        self.save(&list);
        true
    }

    /// A live session opened: outcomes are told there from now on.
    pub fn open(&self, session: &str) {
        self.live.lock().unwrap().insert(session.to_string());
    }

    /// A live session closed: what it took and did not tell waits again; with no session left, it gets its toast.
    pub fn close(&self, session: &str) {
        self.taken.lock().unwrap().retain(|_, s| s != session);
        let none_left = {
            let mut live = self.live.lock().unwrap();
            live.remove(session);
            live.is_empty()
        };
        if !none_left {
            return;
        }
        let mut list = self.list.lock().unwrap();
        let mut changed = false;
        for o in list.iter_mut().filter(|o| !o.told && !o.toasted) {
            self.toast(o);
            o.toasted = true;
            changed = true;
        }
        if changed {
            self.save(&list);
        }
    }

    /// The next outcome for `session` to tell: the oldest made while a live session was open, not told and not taken.
    pub fn next(&self, session: &str) -> Option<Batch> {
        let list = self.list.lock().unwrap();
        let mut taken = self.taken.lock().unwrap();
        let o = list.iter().find(|o| !o.told && !o.toasted && !taken.contains_key(&o.id))?;
        taken.insert(o.id.clone(), session.to_string());
        Some(Batch { ids: vec![o.id.clone()], frame: make::frame(o), fixed: o.fixed(), subject: Some(o.clone()) })
    }

    /// "While you were away" (section 6.5): the newest `AWAY_MAX` outcomes made while no live session was open; the older ones are
    /// on their tickets and marked told now.
    pub fn away(&self, session: &str) -> Option<Batch> {
        let mut list = self.list.lock().unwrap();
        let mut taken = self.taken.lock().unwrap();
        let waiting: Vec<usize> = list.iter().enumerate().filter(|(_, o)| !o.told && o.toasted && !taken.contains_key(&o.id)).map(|(i, _)| i).collect();
        if waiting.is_empty() {
            return None;
        }
        let keep = waiting.len().saturating_sub(AWAY_MAX);
        let more = keep;
        for &i in &waiting[..keep] {
            list[i].told = true;
        }
        let shown: Vec<Outcome> = waiting[keep..].iter().map(|&i| list[i].clone()).collect();
        for o in &shown {
            taken.insert(o.id.clone(), session.to_string());
        }
        if more > 0 {
            self.save(&list);
        }
        let subject = (shown.len() == 1).then(|| shown[0].clone());
        Some(Batch { ids: shown.iter().map(|o| o.id.clone()).collect(), frame: make::away_frame(&shown, more), fixed: make::away_fixed(&shown, more), subject })
    }

    /// The model began to say them: told, never sent again.
    pub fn told(&self, ids: &[String]) {
        self.mark(ids, false);
    }

    /// The connection went before they were said: they wait again.
    pub fn release(&self, ids: &[String]) {
        let mut taken = self.taken.lock().unwrap();
        for id in ids {
            taken.remove(id);
        }
    }

    /// The model stayed silent twice: told no more by voice, and a toast instead.
    pub fn give_up(&self, ids: &[String]) {
        self.mark(ids, true);
    }

    fn mark(&self, ids: &[String], toast: bool) {
        let mut list = self.list.lock().unwrap();
        for o in list.iter_mut().filter(|o| ids.contains(&o.id)) {
            o.told = true;
            if toast && !o.toasted {
                self.toast(o);
                o.toasted = true;
            }
        }
        self.release(ids);
        self.save(&list);
    }

    /// Every outcome kept, oldest first (tests and the log).
    pub fn all(&self) -> Vec<Outcome> {
        self.list.lock().unwrap().clone()
    }
}
