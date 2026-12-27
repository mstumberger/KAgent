//! The queue at work (factory.md sections 12.4 to 12.7, security work): the hook of a saved change, the one task that starts what waits, and
//! the owner's Pause, Resume and Start. Every record is checked again before its plan starts; only plans start here, and a Go the owner
//! said already. An empty queue sets no timer.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};

use super::auto::{self, Check, Now, Want};
use super::limit::next_day;
use super::queue::{Item, ItemState, Queue, WaitingGo, MAX_TRIES};
use super::{store::Phase, Desk, DeskError, Entry, Trigger, RESTARTED};
use crate::tickets::{By, Kind, Mover, State, Ticket, Tickets, Update};

/// A timed wait is slept in pieces, so a machine that was suspended is not late by its sleep.
const NAP: Duration = Duration::from_secs(300);
/// The second try of a plan that could not start.
const RETRY_SECS: i64 = 60;

pub const PAUSED: &str = "Waits: the queue of plans is paused. Press Resume to go on.";
pub const ONE_AT_A_TIME: &str = "Waits: tickets you moved to todo are planned one at a time.";
pub const STOPPED: &str = "you pressed stop";
pub const PAUSED_BY_OWNER: &str = "you paused it";
const NO_QUEUE: &str = "the queue of plans is not running in this process";

/// The states in which nobody waits for a build any more.
pub(super) fn put_away(s: State) -> bool {
    matches!(s, State::Backlog | State::Dropped | State::Done)
}

pub(super) fn gone(s: State) -> String {
    format!("Your Go does not wait any more: the ticket is in {}. Nothing was built.", s.word())
}

/// How long the pump sleeps: `None` without a time to wait for (nothing but the bell wakes it).
pub(super) fn nap(next: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<Duration> {
    next.map(|t| (t - now).to_std().unwrap_or_default().clamp(Duration::from_millis(50), NAP))
}

/// A change was saved (`old`: the state before; `None`: a new ticket). True when it left a record: then nothing else starts the ticket.
pub fn changed(hub: &Tickets, mover: Mover, old: Option<State>, t: &Ticket) -> bool {
    let Some(desk) = hub.desk() else { return false };
    let Some(q) = desk.queue.get() else { return false };
    if t.state != State::Todo {
        if old == Some(State::Todo) {
            q.leave(&t.key);
        }
        if put_away(t.state) && q.go_waits(&t.key) {
            q.forget_go(&t.key);
            desk.note(&t.key, &gone(t.state));
            // The reason on the desk's state is written under its lock, on a task of its own.
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                let key = t.key.clone();
                rt.spawn(async move { desk.clear_reason(&key).await });
            }
        }
        return false;
    }
    match auto::want(mover, old, t, desk.is_on(t)) {
        Want::Nothing => false,
        Want::Outside => {
            desk.note(&t.key, auto::OUTSIDE);
            false
        }
        Want::Queue => {
            let e = desk.entry(&t.key);
            // Being planned (or begun just now) by an earlier move: that plan goes on.
            let begun = q.get().items.into_iter().any(|i| i.key == t.key && i.state == ItemState::Started && (e.round == i.round || e.phase == Phase::Planning));
            if !begun {
                q.put(Item::new(&t.key, mover, Desk::brief_hash(t), e.round));
                desk.wake();
            }
            true
        }
    }
}

impl Desk {
    /// Open the queue with the key that seals it. Without this call there is no queue, and a move starts nothing.
    pub fn open_queue(&self, key: Vec<u8>) {
        let _ = self.queue.set(Queue::open(self.files.dir.join("queue.json"), key));
    }

    /// The one task of the queue. Its first pass is the look at what a restart left, so it starts after `recover`.
    pub fn run_queue(self: &Arc<Self>) {
        let (me, bell) = (Arc::downgrade(self), self.bell.clone());
        tokio::spawn(async move {
            loop {
                let next = match me.upgrade() {
                    Some(desk) => desk.pass(Utc::now()).await,
                    None => return,
                };
                match nap(next, Utc::now()) {
                    None => bell.notified().await,
                    Some(t) => tokio::select! {
                        _ = bell.notified() => {}
                        _ = tokio::time::sleep(t) => {}
                    },
                }
            }
        });
    }

    /// Something changed that may let a record start. Nothing waits: nothing wakes.
    pub fn wake(&self) {
        if self.queue.get().is_some_and(|q| !q.is_empty()) {
            self.bell.notify_one();
        }
    }

    pub(super) fn is_on(&self, t: &Ticket) -> bool {
        auto::is_on(&self.config().auto, t.project.as_deref())
    }

    /// A note of the desk on the ticket, unless it is the last one already.
    pub(super) fn note(&self, key: &str, text: &str) {
        if self.tickets.get(key).is_ok_and(|t| t.notes.last().is_some_and(|n| n.text == text)) {
            return;
        }
        if let Err(e) = self.tickets.update(key, Update { note: Some(text.into()), ..Default::default() }, By::Agent) {
            tracing::warn!(key, "the desk's note was not written: {}", e.message());
        }
    }

    /// A record against the ticket, the settings and the desk's state as they are now.
    pub(super) fn check_item(&self, item: &Item, t: Option<&Ticket>, e: &Entry) -> Check {
        let hash = t.map(Self::brief_hash).unwrap_or_default();
        let plan_waits = e.phase == Phase::Planned && t.is_some_and(|t| !self.is_stale(t, e));
        auto::check(item, &Now { ticket: t, on: t.is_some_and(|t| self.is_on(t)), entry: e, plan_waits, brief_hash: &hash })
    }

    /// Look at the queue once: start what may start. The answer is when to look again if nothing else happens.
    pub(crate) async fn pass(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let q = self.queue.get()?;
        let _one = self.pumping.lock().await;
        // A write that failed is tried again.
        q.change(|_| ());
        self.settle(q, now);
        if q.is_empty() {
            return None;
        }
        if !q.paused() {
            self.start_goes(q).await;
        }
        let waiting = self.waiting(q).await;
        let hold = if q.paused() {
            Some((PAUSED.to_string(), None))
        } else if let Some(h) = self.held(now) {
            Some((h.why, h.until))
        } else if q.get().items.iter().any(|i| i.state == ItemState::Started) {
            Some((ONE_AT_A_TIME.to_string(), None))
        } else {
            None
        };
        if let Some((why, until)) = hold {
            for (i, _) in &waiting {
                self.say(q, &i.key, &why).await;
            }
            return until.filter(|_| !waiting.is_empty());
        }
        let mut next: Option<DateTime<Utc>> = None;
        let mut soonest = |t: DateTime<Utc>| next = Some(next.map_or(t, |n| n.min(t)));
        for (at, (item, t)) in waiting.iter().enumerate() {
            if let Some(t) = item.not_before.filter(|t| *t > now) {
                soonest(t);
                continue;
            }
            if let Some((why, until)) = self.own_hold(t, now) {
                self.say(q, &item.key, &why).await;
                if let Some(t) = until {
                    soonest(t);
                }
                continue;
            }
            if self.begin(q, item, now).await {
                for (i, _) in &waiting[at + 1..] {
                    self.say(q, &i.key, ONE_AT_A_TIME).await;
                }
                return None;
            }
            // The start failed: its second try, or a record that has changed, is for the next look.
            soonest(now + chrono::Duration::seconds(RETRY_SECS));
        }
        next.filter(|_| !q.is_empty())
    }

    /// The records that may start, in their order; the others leave the queue or wait for the owner's look.
    async fn waiting(&self, q: &Queue) -> Vec<(Item, Ticket)> {
        let mut out = Vec::new();
        for item in q.get().items.into_iter().filter(|i| i.state != ItemState::Started) {
            let t = self.tickets.get(&item.key).ok();
            match (self.check_item(&item, t.as_ref(), &self.entry(&item.key)), t) {
                (Check::Ok, Some(t)) => out.push((item, t)),
                (Check::Changed, _) => self.hold_changed(q, &item.key).await,
                (Check::Drop(why), _) => {
                    q.remove(&item.key);
                    self.note(&item.key, &why);
                }
                _ => q.remove(&item.key),
            }
        }
        out.sort_by_key(|(i, t)| (auto::rank(t.priority), i.at));
        out
    }

    async fn hold_changed(&self, q: &Queue, key: &str) {
        q.edit(key, |i| i.state = ItemState::Held);
        self.say(q, key, auto::CHANGED).await;
    }

    /// Why this one ticket cannot be planned now, while others may: the project's rule, the switch, the day's cap.
    fn own_hold(&self, t: &Ticket, now: DateTime<Utc>) -> Option<(String, Option<DateTime<Utc>>)> {
        if let Some(why) = self.blocked(t) {
            return Some((why, None));
        }
        let cap = if t.kind == Some(Kind::Machine) { self.research_ready().err() } else { self.cap_reached() };
        cap.map(|why| (why, Some(next_day(now))))
    }

    /// The reason a record waits: on the record and, once, on the ticket.
    async fn say(&self, q: &Queue, key: &str, why: &str) {
        if q.get().items.iter().any(|i| i.key == key && i.reason == why) {
            return;
        }
        q.edit(key, |i| i.reason = why.into());
        let _guard = self.lock.lock().await;
        let mut e = self.entry(key);
        match e.phase {
            Phase::Planning | Phase::Building => return,
            // Moved back to todo: the desk opens it again.
            Phase::Dropped => e.phase = Phase::Waiting,
            _ => {}
        }
        if let Err(err) = self.wait(&mut e, why.into()) {
            tracing::warn!(key, "the reason was not written: {}", err.message());
        }
    }

    /// Start the plan of a record. The record says `started` first, so a restart in between knows of it.
    async fn begin(&self, q: &Queue, item: &Item, now: DateTime<Utc>) -> bool {
        let key = item.key.as_str();
        q.edit(key, |i| {
            i.state = ItemState::Started;
            i.tries += 1;
            i.not_before = None;
            i.reason.clear();
        });
        match self.start_bound(key, Trigger::Moved, None, Some(item)).await {
            Ok(e) => {
                // The kill switch while the run was being started: it did not see this run.
                if q.paused() {
                    if let (Some(session), Some(run)) = (&e.plan_session, &e.plan_run) {
                        let _ = self.agent.cancel_child(session, run).await;
                    }
                }
                true
            }
            Err(DeskError::Stale(_)) => {
                self.hold_changed(q, key).await;
                false
            }
            Err(e) => {
                tracing::info!(key, "a plan of the queue did not start: {}", e.message());
                self.again(q, key, item.round, Some(now + chrono::Duration::seconds(RETRY_SECS)));
                false
            }
        }
    }

    /// Back in the queue for one more try, or out of it when that was the last.
    fn again(&self, q: &Queue, key: &str, round: u32, not_before: Option<DateTime<Utc>>) {
        let last = q.get().items.iter().any(|i| i.key == key && i.tries >= MAX_TRIES);
        if last {
            q.remove(key);
            return;
        }
        q.edit(key, |i| {
            i.state = ItemState::Queued;
            i.round = round;
            i.not_before = not_before;
        });
        self.note(key, "The plan is tried once more by itself.");
    }

    /// The records that were started: a plan that goes on is left, one that ended leaves the queue, one a restart cut off goes back.
    fn settle(&self, q: &Queue, now: DateTime<Utc>) {
        for i in q.get().items.into_iter().filter(|i| i.state == ItemState::Started) {
            let e = self.entry(&i.key);
            if e.phase == Phase::Planning {
                continue;
            }
            let cut_off = e.phase == Phase::Failed && e.reason == RESTARTED && e.round == i.round + 1;
            if e.round == i.round || cut_off {
                self.again(q, &i.key, e.round, None);
                continue;
            }
            if e.phase == Phase::Failed && e.reason.contains("usage limit") {
                self.limit_seen(&e.reason, now);
            }
            q.remove(&i.key);
        }
    }

    /// The Gos that wait for a free run, oldest first: each is made again in full.
    async fn start_goes(&self, q: &Queue) {
        let Some(engine) = self.engine.get() else { return };
        for g in q.get().goes {
            // A daemon that ended between the start of the run and its record: the run is there, no second one.
            let there = engine.list(None).into_iter().find(|r| r.desk && r.ticket.as_deref() == Some(&g.key) && r.created_at >= g.at);
            if let Some(run) = there {
                q.forget_go(&g.key);
                let _guard = self.lock.lock().await;
                let mut e = self.entry(&g.key);
                if e.phase == Phase::Planned {
                    e.phase = Phase::Building;
                    e.build_run = Some(run.id);
                    e.reason.clear();
                    let _ = self.save(&mut e, None);
                }
                continue;
            }
            if engine.full() {
                return;
            }
            match self.go_again(&g).await {
                Ok(v) if v.go_waits => return,
                Ok(v) => {
                    if let (true, Some(run)) = (q.paused(), &v.build_run) {
                        let _ = engine.stop_run(run).await;
                        return;
                    }
                }
                Err(e) => {
                    let known = q.go_waits(&g.key);
                    q.forget_go(&g.key);
                    self.clear_reason(&g.key).await;
                    if !known {
                        // Taken out while this look went on: that said why already.
                        continue;
                    }
                    if let Ok(t) = self.tickets.get(&g.key) {
                        if put_away(t.state) {
                            self.note(&g.key, &gone(t.state));
                            continue;
                        }
                    }
                    self.note(&g.key, &format!("Your Go was not carried out: {}. Look at the plan and say Go again.", e.message().trim_end_matches('.')));
                }
            }
        }
    }

    async fn clear_reason(&self, key: &str) {
        let _guard = self.lock.lock().await;
        let mut e = self.entry(key);
        if e.phase == Phase::Planned {
            e.reason.clear();
            let _ = self.save(&mut e, None);
        }
    }

    /// Keep a Go that found `workflows.maxRuns` runs active. False: there is no queue, or it is paused, and the Go is refused as ever.
    pub(super) fn keep_go(&self, go: WaitingGo, e: &mut Entry, said: &str) -> Result<bool, DeskError> {
        let Some(q) = self.queue.get().filter(|q| !q.paused()) else { return Ok(false) };
        if q.put_go(go) {
            // By the agent: a note of the owner is part of the brief, and would make the plan he said Go to stale.
            let why = format!("Your Go waits: {said}. The build starts by itself when a run ends, if the ticket and the plan are still the same.");
            e.reason = why.clone();
            self.save(e, Some(why))?;
        }
        Ok(true)
    }

    pub(super) fn forget_go(&self, key: &str) {
        if let Some(q) = self.queue.get() {
            q.forget_go(key);
        }
    }

    /// The kill switch, or the owner's Pause: nothing starts until Resume, over a restart too.
    pub fn pause_queue(&self, why: &str) {
        if let Some(q) = self.queue.get() {
            q.change(|d| {
                if !d.paused {
                    d.paused = true;
                    d.why = why.into();
                }
            });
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
            Check::Ok => q.put(item),
            Check::Drop(why) => return Err(DeskError::Conflict(why)),
            _ => return Err(DeskError::Invalid(format!("{key} is not a ready ticket of kind project, self or machine"))),
        }
        self.wake();
        Ok(())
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
