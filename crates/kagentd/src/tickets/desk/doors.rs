//! The owner's doors to the queue (factory.md section 12.6, security work): the pause of the kill switch, Pause, Resume, Start and the view.
//! Every caller is the owner: his routes, or `Agent::stop_all`.

use kagent_core::audit::remote;
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};

use super::auto::{self, Check};
use super::queue::{Item, ItemState, Queue};
use super::{store::Phase, Desk, DeskError};
use crate::tickets::{Mover, State, Ticket};

pub const STOPPED: &str = "you pressed stop";
pub const PAUSED_BY_OWNER: &str = "you paused it";
const NO_QUEUE: &str = "the queue of plans is not running in this process";

impl Desk {
    /// The kill switch, or the owner's Pause: nothing starts until Resume, over a restart too.
    pub fn pause_queue(&self, why: &str) {
        if let Some(q) = self.queue.get() {
            q.change(|d| {
                if !d.paused {
                    d.paused = true;
                    d.why = why.into();
                }
            });
            self.announce_queue(q);
            if let Some(text) = self.pause_unsaved() {
                self.tickets.tell(AgentEvent::keyed_notice("error", text, "desk:queue"));
            }
            self.wake();
        }
    }

    /// The pause holds and is not in the file: what the owner must know when he pressed Stop.
    pub fn pause_unsaved(&self) -> Option<String> {
        let q = self.queue.get().filter(|q| q.paused())?;
        q.unsaved().map(|e| format!("The queue of plans is paused, but the pause is not on disk yet ({e}): a restart of KAgent now would forget it. Free some space, then press Stop again."))
    }

    pub fn resume_queue(&self) {
        if let Some(q) = self.queue.get() {
            q.change(|d| {
                d.paused = false;
                d.why.clear();
            });
            self.announce_queue(q);
            self.wake();
        }
    }

    /// The owner looked at the ticket and clicked Start (section 12.6): a new record of the ticket as it is now.
    pub async fn press_start(&self, key: &str) -> Result<(), DeskError> {
        let q = self.queue.get().ok_or_else(|| DeskError::Failed(NO_QUEUE.into()))?;
        let _one = self.pumping.lock().await;
        let t = self.tickets.get(key)?;
        let e = self.entry(key);
        if matches!(e.phase, Phase::Planning | Phase::Building) {
            return Err(DeskError::Conflict(format!("{key} is being worked on already ({})", e.phase.word())));
        }
        if t.state != State::Todo {
            return Err(DeskError::Conflict(format!("{key} is not in todo: move it there first")));
        }
        let item = Item::new(key, Mover::OwnerWindow, Self::brief_hash(&t), e.round);
        match self.check_item(&item, Some(&t), &e) {
            Check::Ok if item.started_by.is_some() && Self::is_the_windows(q, &item) => {}
            Check::Ok => {
                let by = item.started_by.clone();
                q.put(item);
                // Asked after the record is where a revoke looks for it: one of the two sees the other.
                if remote::is_out(&by) {
                    q.remove(key);
                    return Err(DeskError::Conflict(remote::REVOKED.into()));
                }
            }
            Check::Drop(why) => return Err(DeskError::Conflict(why)),
            _ => return Err(DeskError::Invalid(format!("{key} is not a ready ticket of kind project, self or machine"))),
        }
        self.announce_queue(q);
        self.wake();
        Ok(())
    }

    /// The queue changed without a change of a ticket: the windows read the list again.
    fn announce_queue(&self, q: &Queue) {
        for i in q.get().items {
            let project = self.tickets.get(&i.key).ok().and_then(|t| t.project);
            self.tickets.announce(&i.key, project.as_deref(), false);
        }
    }

    /// Queued already, as the ticket is now, by the owner at the machine: a phone's Start does not make that record its own.
    fn is_the_windows(q: &Queue, item: &Item) -> bool {
        q.get().items.iter().any(|i| i.key == item.key && i.state == ItemState::Queued && i.started_by.is_none() && i.brief_hash == item.brief_hash && i.round == item.round)
    }

    /// `GET /api/desk/queue`.
    pub fn queue_view(&self) -> Value {
        let Some(q) = self.queue.get() else { return json!({"paused": true, "why": NO_QUEUE, "items": [], "goes": [], "unsaved": null}) };
        let d = q.get();
        let mut items: Vec<(Item, Option<Ticket>)> = d.items.into_iter().map(|i| (i.clone(), self.tickets.get(&i.key).ok())).collect();
        items.sort_by_key(|(i, t)| (i.state != ItemState::Started, i.state == ItemState::Held, t.as_ref().map_or(u8::MAX, |t| auto::rank(t.priority)), i.at));
        let rows: Vec<Value> = items
            .iter()
            .enumerate()
            .map(|(n, (i, t))| json!({"key": i.key, "title": t.as_ref().map(|t| &t.title), "state": i.state, "position": n + 1, "reason": i.reason, "at": i.at, "notBefore": i.not_before, "tries": i.tries}))
            .collect();
        json!({"paused": d.paused, "why": d.why, "items": rows, "goes": d.goes.iter().map(|g| json!({"key": g.key, "at": g.at})).collect::<Vec<_>>(), "unsaved": q.unsaved()})
    }
}
