//! From an event to a run, or to the decision that says why not (triggers.md section 5). The tests stand in the order of the spec; the claim
//! is written before the start (`claim.rs`), and every start goes through `start`, one at a time.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Local};
use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::permission::PermissionMode;
use kagent_core::workflow::approval::{wider, Approval};
use kagent_core::workflow::event::Event;
use kagent_core::workflow::Run;
use serde_json::json;
use tokio::sync::Notify;

use super::claim::{Claim, Receipt, ReceiptState, Receipts};
use super::log::Log;
use super::seal::Seal;
use super::state::{Mismatch, Queued, States};
use super::store::{TriggerError, TriggerStore};
use super::{filter, Trigger, MAX_DEPTH};
use crate::tasks::store::Target;
use crate::tasks::store::policy::{decide, Due, Last, Tick, Word};

const CHAIN: &str = "it comes from a chain of 3 runs that triggers started, or from a run KAgent no longer has: the chain ends here";
const _: () = assert!(MAX_DEPTH == 3);

pub type Clock = Arc<dyn Fn() -> DateTime<Local> + Send + Sync>;

/// A run a trigger started, as the engine has it.
#[derive(Debug, Clone)]
pub struct Started {
    pub id: String,
    pub key: String,
    pub started: DateTime<Local>,
    pub finished: Option<DateTime<Local>>,
    pub failed: bool,
}

/// The engine as the triggers see it.
#[async_trait]
pub trait RunStarter: Send + Sync {
    /// The workflow or flow, the profiles of its workers and the settings that decide its power in `project` now, or why it cannot run.
    fn approval(&self, target: Target, project: &str) -> Result<Approval, String>;
    /// The permission mode now.
    fn mode(&self) -> PermissionMode;
    /// Start the trigger's workflow or flow, unattended, only when what the owner approved still holds. An error: no run was made.
    async fn start(&self, trigger: &Trigger, event: &Event, depth: u32) -> Result<String, String>;
    /// The depth of the run that pushed the branch or the commit of a pull request (0: none did, or one no trigger started). `None`: the
    /// branch is one of a run that is not here.
    fn pushed_by(&self, branch: &str, commit: &str) -> Option<u32>;
    /// How deep a run stands in a chain of triggers (0: no trigger began it).
    fn depth(&self, run: &Run) -> u32;
    /// The runs of a trigger.
    fn runs(&self, trigger: &str) -> Vec<Started>;
}

/// What came of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fired {
    Run(String),
    Not(Word),
}

/// The key that is starting, taken back when the start ends or its caller goes away.
struct Starting<'a>(&'a Mutex<Option<String>>);

impl<'a> Starting<'a> {
    fn new(slot: &'a Mutex<Option<String>>, key: &str) -> Self {
        *slot.lock().unwrap() = Some(key.to_string());
        Self(slot)
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

pub struct Triggers {
    pub store: TriggerStore,
    pub(super) receipts: Receipts,
    pub(super) log: Log,
    pub(super) states: States,
    pub(super) seal: Seal,
    pub(super) starter: Arc<dyn RunStarter>,
    pub(super) clock: Clock,
    audit: Option<Arc<AuditLog>>,
    /// One event at a time: the policy, the count of the day and the claim are read and written under it.
    one: tokio::sync::Mutex<()>,
    /// The key that is being started now: its receipt is claimed and has no run yet.
    starting: Mutex<Option<String>>,
    trimmed: Mutex<Option<DateTime<Local>>>,
    /// The times of the calls to GitHub (`source_github.rs`).
    pub(super) calls: PathBuf,
    /// A trigger changed, or an event was kept: the loop of the poll looks again.
    pub(super) wake: Notify,
}

impl Triggers {
    /// `file` is `<config>/triggers.json`, `data` is `<data>/triggers`. Nothing is started here (the owner's decision D8): a claimed receipt
    /// whose run is there becomes `started`, one without a run waits for the owner. `seal` signs what is kept on the disk.
    pub fn new(file: &Path, data: &Path, starter: Arc<dyn RunStarter>, clock: Clock, audit: Option<Arc<AuditLog>>, seal: Seal) -> Self {
        let me = Self {
            store: TriggerStore::load(file.to_path_buf(), seal.clone()),
            receipts: Receipts::new(data.join("receipts"), seal.clone()),
            log: Log::new(data.join("decisions")),
            states: States::new(data.join("state")),
            seal,
            starter,
            clock,
            audit,
            one: Default::default(),
            starting: Default::default(),
            trimmed: Default::default(),
            calls: data.join("calls.json"),
            wake: Notify::new(),
        };
        me.trim();
        for t in me.store.list() {
            me.settle(&t.id);
        }
        me
    }

    pub(super) fn now(&self) -> DateTime<Local> {
        (self.clock)()
    }

    /// A change line with ids and fixed words, never an event's text.
    pub(super) fn audit(&self, trigger: &str, act: &str, run: Option<&str>) {
        if let Some(e) = self.audit.as_ref().and_then(|a| a.append(AuditKind::Change, "triggers", json!({"trigger": {"id": trigger, "act": act, "run": run}})).err()) {
            tracing::warn!("audit append failed: {e:#}");
        }
    }

    /// Once a day at most.
    fn trim(&self) {
        let now = self.now();
        let mut last = self.trimmed.lock().unwrap();
        if last.is_none_or(|t| now - t >= Duration::days(1)) {
            self.receipts.trim(now);
            *last = Some(now);
        }
    }

    /// The crash between a start and the second write of its receipt: the run is there, so the receipt says so. Starts nothing.
    fn settle(&self, trigger: &str) {
        let claimed: Vec<Receipt> = self.receipts.list(trigger).into_iter().filter(|r| r.state == ReceiptState::Claimed).collect();
        if claimed.is_empty() {
            return;
        }
        let runs = self.starter.runs(trigger);
        for mut receipt in claimed {
            if let Some(run) = runs.iter().find(|r| r.key == receipt.key) {
                self.mark(trigger, &mut receipt, ReceiptState::Started, Some(run.id.clone()), None);
            }
        }
    }

    fn mark(&self, trigger: &str, receipt: &mut Receipt, state: ReceiptState, run: Option<String>, reason: Option<String>) {
        (receipt.state, receipt.run, receipt.reason) = (state, run, reason);
        if let Err(e) = self.receipts.save(trigger, receipt) {
            tracing::warn!(trigger, "the receipt could not be updated: {e}");
        }
    }

    /// The receipts that started no run: claimed (a crash) or refused by the engine. The one that is starting now is not among them.
    pub fn unstarted(&self, trigger: &str) -> Vec<Receipt> {
        self.settle(trigger);
        let starting = self.starting.lock().unwrap().clone();
        self.receipts.list(trigger).into_iter().filter(|r| r.state != ReceiptState::Started && starting.as_ref() != Some(&r.key)).collect()
    }

    fn not(&self, t: &Trigger, word: Word, reason: impl Into<String>, key: Option<String>, run: Option<String>) -> Fired {
        self.log.note(&t.id, self.now(), word, reason.into(), key, run);
        Fired::Not(word)
    }

    /// An event of the source of trigger `id`; `cause` is the depth of the run that caused it (0: none, or one no trigger started).
    /// `None`: the trigger is off or gone.
    pub async fn handle(&self, id: &str, event: &Event, cause: u32) -> Option<Fired> {
        let _one = self.one.lock().await;
        self.trim();
        self.kept(id).await;
        let t = self.store.get(id).ok().filter(|t| t.enabled)?;
        if let Err(why) = event.check() {
            return Some(self.not(&t, Word::InvalidEvent, why, None, None));
        }
        let key = || Some(event.key());
        if let Err(why) = filter::matches(&t.source, event) {
            return Some(self.not(&t, Word::Filtered, why, key(), None));
        }
        if cause >= MAX_DEPTH {
            return Some(self.not(&t, Word::ChainLimit, CHAIN, key(), None));
        }
        if let Some(before) = self.existing(&t, event) {
            return Some(before);
        }
        if let Err((word, why)) = self.still_approved(&t) {
            return Some(self.not(&t, word, why, key(), None));
        }
        let (running, run, last) = self.last(id);
        let now = self.now();
        let due = Due { slot: now, on_time: Duration::MAX, times: 1 };
        match decide(now, &due, running.as_deref(), last.as_ref(), &t.policy.schedule(), false) {
            Tick::Start { .. } => Some(self.start(&t, event, cause + 1, false).await),
            Tick::Skip(word, why) => Some(self.not(&t, word, why, key(), run)),
            Tick::Queue(_) if self.states.get(id).queued.is_some() => Some(self.not(&t, Word::Overlap, "one event is already waiting for the last run to end", key(), run)),
            Tick::Queue(why) => {
                self.states.change(id, |s| s.queued = Queued::signed(id, now, event.clone(), cause + 1, &self.seal));
                self.wake.notify_one();
                Some(self.not(&t, Word::Queued, format!("kept until the last run ends: {why}"), key(), run))
            }
            Tick::Wait => None,
        }
    }

    /// The kept event of a trigger, when its last run ended and the pause is over.
    pub async fn retry_kept(&self, id: &str) -> Option<Fired> {
        let _one = self.one.lock().await;
        self.kept(id).await
    }

    async fn kept(&self, id: &str) -> Option<Fired> {
        let kept = self.states.get(id).queued?;
        let t = self.store.get(id).ok().filter(|t| t.enabled)?;
        let (running, _, last) = self.last(id);
        let due = Due { slot: kept.at, on_time: Duration::MAX, times: 1 };
        if decide(self.now(), &due, running.as_deref(), last.as_ref(), &t.policy.schedule(), true) == Tick::Wait {
            return None;
        }
        // The file is in the owner's data folder, but nothing starts from a record that another program wrote or that does not pass today.
        let no = if !kept.holds(id, &self.seal) {
            Some(self.not(&t, Word::InvalidEvent, "the kept event does not carry KAgent's signature", None, None))
        } else if let Err((word, why)) = self.passes(&t, &kept.event, kept.depth) {
            let key = (word != Word::InvalidEvent).then(|| kept.event.key());
            Some(self.not(&t, word, why, key, None))
        } else {
            self.existing(&t, &kept.event)
        };
        match no {
            Some(no) => {
                self.states.change(id, |s| s.queued = None);
                Some(no)
            }
            None => Some(self.start(&t, &kept.event, kept.depth, true).await),
        }
    }

    /// The tests of an event that is started later than it came: they may say something else by now.
    fn passes(&self, t: &Trigger, event: &Event, depth: u32) -> Result<(), (Word, String)> {
        event.check().map_err(|why| (Word::InvalidEvent, why))?;
        filter::matches(&t.source, event).map_err(|why| (Word::Filtered, why))?;
        if depth > MAX_DEPTH {
            return Err((Word::ChainLimit, CHAIN.into()));
        }
        self.still_approved(t)
    }

    /// What is there for the event already: a receipt, or a run whose receipt is gone.
    fn existing(&self, t: &Trigger, event: &Event) -> Option<Fired> {
        if let Some(found) = self.receipts.found(&t.id, event) {
            return Some(self.seen_before(t, event, found));
        }
        let run = self.starter.runs(&t.id).into_iter().find(|r| r.key == event.key())?;
        Some(self.not(t, Word::Duplicate, "a run of this event is there already", Some(event.key()), Some(run.id)))
    }

    fn seen_before(&self, t: &Trigger, event: &Event, found: Claim) -> Fired {
        match found {
            Claim::Mismatch => {
                let (at, key) = (self.now(), event.key());
                self.states.change(&t.id, |s| s.mismatch = Some(Mismatch { at, key: key.clone() }));
                self.not(t, Word::PayloadMismatch, "this event was claimed before with other contents", Some(key), None)
            }
            Claim::Duplicate(run) => self.not(t, Word::Duplicate, "this event was claimed before", Some(event.key()), run),
            Claim::Mine(_) => self.not(t, Word::Refused, "the receipt is not usable", Some(event.key()), None),
        }
    }

    /// What would run is what the owner approved (triggers.md section 2, rule 4). The engine tests it again at the start.
    pub(super) fn still_approved(&self, t: &Trigger) -> Result<(), (Word, String)> {
        match self.starter.approval(t.target(), &t.project) {
            Ok(now) if now.hash == t.definition_hash => wider(self.starter.mode(), t.permission_mode).map_or(Ok(()), |why| Err((Word::PermissionWider, why))),
            Ok(now) => Err((Word::DefinitionChanged, now.changed_since(&t.approved))),
            Err(why) => Err((Word::NotUsable, why)),
        }
    }

    /// What of the trigger still goes (in words, and its id), and its last run.
    fn last(&self, id: &str) -> (Option<String>, Option<String>, Option<Last>) {
        let runs = self.starter.runs(id);
        let going = runs.iter().find(|r| r.finished.is_none()).map(|r| r.id.clone());
        let last = runs.into_iter().max_by_key(|r| r.started).map(|r| Last { started: r.started, finished: r.finished, failed: r.failed });
        (going.as_ref().map(|id| format!("{id} of this trigger is still going")), going, last)
    }

    /// The end of the way: the limit of the day, the claim, then the start. `kept`: the event is the kept one, let go when its receipt is on
    /// the disk and not before.
    async fn start(&self, t: &Trigger, event: &Event, depth: u32, kept: bool) -> Fired {
        let let_go = || {
            if kept {
                self.states.change(&t.id, |s| s.queued = None);
            }
        };
        let now = self.now();
        let key = event.key();
        if self.receipts.today(&t.id, now) >= t.policy.max_per_day as usize {
            let_go();
            return self.not(t, Word::DailyLimit, format!("{} runs were started today, the most this trigger may", t.policy.max_per_day), Some(key), None);
        }
        let claim = self.receipts.claim(&t.id, event, depth, now);
        if claim.is_ok() {
            let_go();
        }
        match claim {
            Ok(Claim::Mine(receipt)) => match self.run(t, *receipt).await {
                Ok(run) => Fired::Run(run),
                Err(why) => self.not(t, Word::Refused, why, Some(key), None),
            },
            Ok(found) => self.seen_before(t, event, found),
            Err(e) => self.not(t, Word::Refused, format!("the receipt could not be written, so nothing was started: {e}"), Some(key), None),
        }
    }

    /// Start the run of a receipt that is on the disk as `claimed`, and write what came of it.
    async fn run(&self, t: &Trigger, mut receipt: Receipt) -> Result<String, String> {
        let _starting = Starting::new(&self.starting, &receipt.key);
        let out = self.starter.start(t, &receipt.event, receipt.depth).await;
        match &out {
            Ok(run) => {
                self.mark(&t.id, &mut receipt, ReceiptState::Started, Some(run.clone()), None);
                self.audit(&t.id, "started", Some(run));
            }
            Err(why) => self.mark(&t.id, &mut receipt, ReceiptState::Refused, None, Some(kagent_core::agent::children::cut(why, 400).to_string())),
        }
        out
    }

    /// The owner's Start now of a receipt that started nothing (triggers.md section 4, rule 6): past the policy, past nothing else.
    pub async fn start_now(&self, id: &str, hash: &str) -> Result<String, TriggerError> {
        let _one = self.one.lock().await;
        let t = self.store.get(id)?;
        let mut receipt = self.receipts.get(id, hash).ok_or_else(|| TriggerError::NotFound("no such receipt".into()))?;
        if receipt.state == ReceiptState::Started {
            return Err(TriggerError::Conflict("this event has started its run".into()));
        }
        if !receipt.intact() || receipt.hash() != hash {
            return Err(TriggerError::Conflict("the receipt was changed: nothing is started from it".into()));
        }
        if let Some(run) = self.starter.runs(id).into_iter().find(|r| r.key == receipt.key) {
            self.mark(id, &mut receipt, ReceiptState::Started, Some(run.id.clone()), None);
            return Ok(run.id);
        }
        if !t.enabled {
            return Err(TriggerError::Conflict("the trigger is off: switch it on first".into()));
        }
        self.passes(&t, &receipt.event, receipt.depth).map_err(|(_, why)| TriggerError::Conflict(why))?;
        // On the disk as claimed before the start, as for an event: a crash now leaves it for the owner again.
        (receipt.state, receipt.reason) = (ReceiptState::Claimed, None);
        self.receipts.save(id, &receipt).map_err(|e| TriggerError::Failed(format!("the receipt could not be written, so nothing was started: {e}")))?;
        self.audit(id, "startNow", None);
        self.run(&t, receipt).await.map_err(TriggerError::Conflict)
    }
}
