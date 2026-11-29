//! The tracker on a fake desktop: a script of windows, idle times and locks, and a clock the tests move.

mod engine;
mod scope;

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
