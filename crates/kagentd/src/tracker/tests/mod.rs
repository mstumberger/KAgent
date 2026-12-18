//! The tracker on a fake desktop: a script of windows, idle times and locks, and a clock the tests move.

pub mod attend;
mod breaks;
mod engine;
mod evidence;
mod log_doors;
mod review;
mod scope;
mod tool;
mod tool_rule;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{NaiveDate, NaiveDateTime};
use kagent_core::platform::active::Focused;

use super::engine::{Engine, State};
use super::settings::TrackerSection;
use super::source::Source;
use super::store::Store;
use super::{Activity, Kind, Tracker};

/// What the fake desktop says on one tick.
#[derive(Clone, Debug)]
pub struct Scene {
    pub locked: bool,
    pub idle: Result<u64, String>,
    pub window: Result<Option<Focused>, String>,
}

pub fn win(class: &str, title: &str) -> Focused {
    Focused { class: class.into(), title: title.into(), pid: 0 }
}

/// A scene with the owner at the machine in `window`.
pub fn at(class: &str, title: &str) -> Scene {
    Scene { locked: false, idle: Ok(0), window: Ok(Some(win(class, title))) }
}

/// A desktop that says what the test says, and counts what was read.
#[derive(Default)]
pub struct Fake {
    pub scene: Mutex<Option<Scene>>,
    pub reads: Mutex<Vec<&'static str>>,
}

impl Fake {
    pub fn set(&self, scene: Scene) {
        *self.scene.lock().unwrap() = Some(scene);
    }
    pub fn read(&self, what: &'static str) {
        self.reads.lock().unwrap().push(what);
    }
    pub fn count(&self, what: &str) -> usize {
        self.reads.lock().unwrap().iter().filter(|r| **r == what).count()
    }
    fn scene(&self) -> Scene {
        self.scene.lock().unwrap().clone().expect("the test set a scene")
    }
}

#[async_trait]
impl Source for Fake {
    async fn locked(&self) -> bool {
        self.read("locked");
        self.scene().locked
    }
    async fn idle_secs(&self) -> Result<u64, String> {
        self.read("idle");
        self.scene().idle
    }
    async fn window(&self) -> Result<Option<Focused>, String> {
        self.read("window");
        self.scene().window
    }
}

/// The daemon's side, scripted: the in-progress tickets by folder, and what was notified and said.
#[derive(Default)]
pub struct FakeEnv {
    pub progress: Mutex<Vec<(String, String)>>,
    pub notes: Mutex<Vec<(String, String)>>,
    pub said: Mutex<Vec<String>>,
    pub urgencies: Mutex<Vec<crate::notify::Urgency>>,
    /// The provider of the Brain when it is a cloud model.
    pub cloud: Mutex<Option<String>>,
    /// Whether something can speak (a live session or a text-to-speech provider).
    pub voice: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl super::env::Env for FakeEnv {
    fn in_progress(&self, folder: &str) -> Option<String> {
        self.progress.lock().unwrap().iter().find(|(f, _)| std::path::Path::new(folder).starts_with(f)).map(|(_, k)| k.clone())
    }
    async fn notify(&self, title: &str, body: &str, urgency: crate::notify::Urgency) {
        self.urgencies.lock().unwrap().push(urgency);
        self.notes.lock().unwrap().push((title.into(), body.into()));
    }
    fn brain_cloud(&self) -> Option<String> {
        self.cloud.lock().unwrap().clone()
    }
    async fn say(&self, text: &str) -> bool {
        if !self.voice.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        self.said.lock().unwrap().push(text.into());
        true
    }
}

pub fn on() -> TrackerSection {
    TrackerSection { enabled: true, ..Default::default() }
}

/// A Monday at 10:00 local: inside the default work hours.
pub fn monday_ten() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 11, 30).unwrap().and_hms_opt(10, 0, 0).unwrap()
}

pub fn keep(t: &str) -> String {
    t.to_string()
}

pub struct Rig {
    pub store: Arc<Store>,
    pub engine: Engine,
    pub fake: Fake,
    pub cfg: TrackerSection,
    pub now: i64,
    pub local: NaiveDateTime,
}

impl Rig {
    pub fn new() -> Self {
        let store = Arc::new(Store::memory().unwrap());
        Self { engine: Engine::new(store.clone()), store, fake: Fake::default(), cfg: on(), now: 1_000_000, local: monday_ten() }
    }

    /// One tick `secs` after the last one.
    pub async fn tick(&mut self, secs: i64, scene: Scene) -> State {
        self.now += secs;
        self.fake.set(scene);
        self.engine.tick(&self.fake, &self.cfg, self.now, self.local, &keep).await.state
    }

    pub fn all(&self) -> Vec<Activity> {
        self.store.between(0, i64::MAX).unwrap()
    }
}
