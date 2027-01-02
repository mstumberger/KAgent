//! The triggers' tests (triggers.md section 9): a fake starter, a fake `gh`, temporary folders, a clock that is given.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Local, TimeZone};
use kagent_core::permission::PermissionMode;
use kagent_core::workflow::approval::Approval;
use kagent_core::workflow::event::{Event, Outcome, PrEvent};

use super::fire::{Fired, RunStarter, Started, Triggers};
use super::seal::Seal;
use super::{Source, Trigger, TriggerPolicy};
use crate::tasks::store::policy::Word;
use crate::tasks::store::Target;

mod cards;
mod chain;
mod claim;
mod filter;
mod fire;
mod flow;
mod github;
mod http;
mod loops;
mod poll;
mod run;
mod seal;
mod store;

const HASH: &str = "h1";

fn key() -> Seal {
    Seal::new(Some(b"the key of the tests".to_vec()))
}

/// A workflow whose definition has this hash.
fn seen(hash: &str) -> Approval {
    Approval { hash: hash.into(), parts: [("workflow/plan-only".to_string(), hash.to_string())].into(), shown: hash.into() }
}

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

fn play(hook: &Hook) {
    let what = hook.lock().unwrap().take();
    if let Some(what) = what {
        what();
    }
}

/// The engine: it counts starts and looks at the disk at the moment of each.
struct Fake {
    now_is: Mutex<Result<Approval, String>>,
    mode: Mutex<PermissionMode>,
    /// Done once when the approval is looked at, and once inside a start: what happens in the middle of something.
    at_look: Hook,
    at_start: Hook,
    refuse: Mutex<Option<String>>,
    /// The process dies in the middle of the start: it never answers. `made`: whether the run was on the disk already.
    dies: Mutex<Option<bool>>,
    /// A started run goes on until `end_all`; else it ends at once.
    long: AtomicBool,
    runs: Mutex<Vec<Started>>,
    asked: Mutex<Vec<(Event, u32)>>,
    receipts: PathBuf,
    /// Every start found its receipt on the disk as `claimed`.
    claimed_first: AtomicBool,
    /// What `pushed_by` says.
    pushed_by: Mutex<Option<u32>>,
    now: Arc<Mutex<DateTime<Local>>>,
}

#[async_trait]
impl RunStarter for Fake {
    fn approval(&self, _target: Target, _project: &str) -> Result<Approval, String> {
        play(&self.at_look);
        self.now_is.lock().unwrap().clone()
    }

    fn mode(&self) -> PermissionMode {
        *self.mode.lock().unwrap()
    }

    async fn start(&self, t: &Trigger, event: &Event, depth: u32) -> Result<String, String> {
        let file = self.receipts.join(&t.id).join(format!("{}.json", kagent_core::workflow::event::sha256_hex(event.key().as_bytes())));
        let on_disk = std::fs::read_to_string(file).unwrap_or_default();
        if !on_disk.contains("\"state\": \"claimed\"") {
            self.claimed_first.store(false, Ordering::SeqCst);
        }
        self.asked.lock().unwrap().push((event.clone(), depth));
        play(&self.at_start);
        if let Some(why) = self.refuse.lock().unwrap().clone() {
            return Err(why);
        }
        let dies = *self.dies.lock().unwrap();
        let now = *self.now.lock().unwrap();
        let id = format!("run_{:08x}", self.asked.lock().unwrap().len());
        if dies != Some(false) {
            self.runs.lock().unwrap().push(Started { id: id.clone(), key: event.key(), started: now, finished: (!self.long.load(Ordering::SeqCst)).then_some(now), failed: false });
        }
        if dies.is_some() {
            std::future::pending::<()>().await;
        }
        Ok(id)
    }

    fn pushed_by(&self, _branch: &str, _commit: &str) -> Option<u32> {
        *self.pushed_by.lock().unwrap()
    }

    fn depth(&self, run: &kagent_core::workflow::Run) -> u32 {
        run.trigger.as_ref().map_or(0, |t| t.depth)
    }

    fn runs(&self, _trigger: &str) -> Vec<Started> {
        self.runs.lock().unwrap().clone()
    }
}

impl Fake {
    fn starts(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// Every run that goes ends now.
    fn end_all(&self) {
        let now = *self.now.lock().unwrap();
        self.runs.lock().unwrap().iter_mut().filter(|r| r.finished.is_none()).for_each(|r| r.finished = Some(now));
    }
}

struct Rig {
    dir: tempfile::TempDir,
    fake: Arc<Fake>,
    now: Arc<Mutex<DateTime<Local>>>,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::Builder::new().prefix("kagent-trg-").tempdir().unwrap();
        let now = Arc::new(Mutex::new(Local.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap()));
        let fake = Fake {
            now_is: Mutex::new(Ok(seen(HASH))),
            mode: Default::default(),
            at_look: Default::default(),
            at_start: Default::default(),
            refuse: Default::default(),
            dies: Default::default(),
            long: Default::default(),
            runs: Default::default(),
            asked: Default::default(),
            receipts: dir.path().join("data/receipts"),
            claimed_first: AtomicBool::new(true),
            pushed_by: Mutex::new(Some(0)),
            now: now.clone(),
        };
        Rig { dir, fake: Arc::new(fake), now }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("config/triggers.json")
    }

    /// The daemon starts, over the same folders.
    fn boot(&self) -> Arc<Triggers> {
        let now = self.now.clone();
        Arc::new(Triggers::new(&self.file(), &self.dir.path().join("data"), self.fake.clone(), Arc::new(move || *now.lock().unwrap()), None, key()))
    }

    fn pass(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }

    /// A trigger that is on, as the owner's two clicks make it.
    fn on(&self, t: &Triggers, trigger: Trigger) -> String {
        let made = t.store.create(trigger).unwrap();
        t.store.replace(Trigger { enabled: true, ..made.clone() }).unwrap();
        made.id
    }

    fn words(&self, t: &Triggers, id: &str) -> Vec<Word> {
        t.log.list(id).iter().map(|d| d.decision).collect()
    }
}

fn github() -> Source {
    serde_json::from_value(serde_json::json!({"type": "github", "repositories": ["me/app"], "events": ["pr_opened", "pr_updated", "checks_failed", "review_submitted"]})).unwrap()
}

fn after_run() -> Source {
    Source::Run { workflows: vec![], outcomes: vec![Outcome::Done], project: None }
}

/// No pause and runs that end at once: what a test does not ask about does not stop an event.
fn trigger(source: Source) -> Trigger {
    let policy = TriggerPolicy { cooldown_sec: 0, ..Default::default() };
    Trigger { id: String::new(), name: "look".into(), enabled: false, workflow: "plan-only".into(), flow: None, definition_hash: HASH.into(), approved: seen(HASH).parts, permission_mode: PermissionMode::Ask, project: "/tmp".into(), goal: "Look at it.".into(), source, policy, on_approval: Default::default(), mac: String::new(), problem: None }
}

/// Pull request 7 with a commit made of `c`.
fn pr(c: char) -> Event {
    Event::Github {
        repository: "me/app".into(),
        number: 7,
        event: PrEvent::PrUpdated,
        branch: "fix/parser".into(),
        commit: c.to_string().repeat(40),
        review: None,
        author: "octocat".into(),
        bot: false,
        draft: false,
        fork: false,
        stranger: false,
        labels: vec![],
        title: "Fix the parser".into(),
    }
}

/// The same record with one field changed.
fn changed(event: &Event, field: &str, value: serde_json::Value) -> Event {
    let mut v = serde_json::to_value(event).unwrap();
    v[field] = value;
    serde_json::from_value(v).unwrap()
}
