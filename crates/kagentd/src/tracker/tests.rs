//! The tracker on a fake desktop: a script of windows, idle times and locks, and a clock the tests move.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{NaiveDate, NaiveDateTime};
use kagent_core::platform::active::Focused;

use super::engine::{Engine, State};
use super::settings::TrackerSection;
use super::source::Source;
use super::store::Store;
use super::{Activity, Kind};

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
}

impl Rig {
    pub fn new() -> Self {
        let store = Arc::new(Store::memory().unwrap());
        Self { engine: Engine::new(store.clone()), store, fake: Fake::default(), cfg: on(), now: 1_000_000 }
    }

    /// One tick `secs` after the last one.
    pub async fn tick(&mut self, secs: i64, scene: Scene) -> State {
        self.now += secs;
        self.fake.set(scene);
        self.engine.tick(&self.fake, &self.cfg, self.now, monday_ten(), &keep).await.state
    }

    pub fn all(&self) -> Vec<Activity> {
        self.store.between(0, i64::MAX).unwrap()
    }
}

#[tokio::test]
async fn off_by_default_samples_nothing() {
    let mut r = Rig::new();
    r.cfg = TrackerSection::default();
    assert!(!r.cfg.enabled);
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::Off);
    assert!(r.fake.reads.lock().unwrap().is_empty(), "not even the lock was asked");
    assert!(r.all().is_empty());
}

#[tokio::test]
async fn consecutive_samples_of_one_thing_are_one_activity_and_a_switch_touches() {
    let mut r = Rig::new();
    for _ in 0..4 {
        assert_eq!(r.tick(5, at("code", "main.rs - KAgent")).await, State::Recording);
    }
    r.tick(5, at("brave", "Docs")).await;
    r.tick(5, at("brave", "Docs")).await;
    let a = r.all();
    assert_eq!(a.len(), 2, "{a:?}");
    assert_eq!((a[0].app.as_str(), a[0].start, a[0].end), ("code", 1_000_005, 1_000_025));
    assert_eq!((a[1].app.as_str(), a[1].start, a[1].end), ("brave", 1_000_025, 1_000_030));
    assert_eq!(a[0].end, a[1].start, "no gap and no overlap");
    assert!(a.iter().all(|x| x.kind == Kind::Work && x.url.is_empty()));
}

#[tokio::test]
async fn nothing_is_read_or_stored_while_locked_idle_paused_or_out_of_hours() {
    let mut r = Rig::new();
    r.tick(5, at("code", "main.rs")).await;
    r.tick(5, at("code", "main.rs")).await;
    // Locked: the activity is closed where the owner was last seen, and the window is not read.
    let windows = r.fake.count("window");
    let locked = Scene { locked: true, ..at("code", "secret") };
    assert_eq!(r.tick(5, locked.clone()).await, State::Locked);
    assert_eq!(r.tick(300, locked).await, State::Locked);
    assert_eq!(r.fake.count("window"), windows, "the window is not read while locked");
    assert_eq!(r.all().len(), 1);
    assert_eq!(r.all()[0].end, 1_000_010, "closed at the last time he was seen");
    // Idle for a minute (the threshold): closed at the moment the idle began.
    r.cfg.idle_min = 1;
    for _ in 0..20 {
        r.tick(5, at("code", "main.rs")).await;
    }
    let idle = Scene { idle: Ok(60), ..at("code", "main.rs") };
    let windows = r.fake.count("window");
    assert_eq!(r.tick(5, idle).await, State::Idle);
    assert_eq!(r.fake.count("window"), windows, "the window is not read while idle");
    let a = r.all();
    assert_eq!(a.len(), 2);
    assert_eq!(a[1].end, r.now - 60, "the activity ends when the idle began, not when it was noticed");
    // Paused: no read at all.
    r.engine.pause(r.now, Some(30));
    let before = r.fake.reads.lock().unwrap().len();
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::Paused);
    assert_eq!(r.fake.reads.lock().unwrap().len(), before, "nothing is read while paused");
    assert_eq!(r.all().len(), 2, "and nothing is stored");
    // The pause ends by itself, and a resume ends it at once.
    assert_eq!(r.tick(30 * 60 + 1, at("code", "main.rs")).await, State::Recording);
    r.engine.pause(r.now, None);
    assert_eq!(r.tick(3600, at("code", "main.rs")).await, State::Paused, "until resumed");
    r.engine.resume();
    assert_eq!(r.tick(5, at("code", "main.rs")).await, State::Recording);
}

#[tokio::test]
async fn a_suspend_closes_the_activity_where_it_was_last_seen() {
    let mut r = Rig::new();
    r.tick(5, at("code", "main.rs")).await;
    r.tick(5, at("code", "main.rs")).await;
    // The lid was closed for two hours; the first tick after is a new activity, not a two-hour one.
    r.tick(7200, at("code", "main.rs")).await;
    let a = r.all();
    assert_eq!(a.len(), 2, "{a:?}");
    assert_eq!(a[0].end, 1_000_010);
    assert_eq!(a[1].start, 1_000_010 + 7200);
}

#[tokio::test]
async fn a_session_that_cannot_be_read_records_nothing_and_says_why() {
    let mut r = Rig::new();
    let gone = Scene { window: Err("not available on this session".into()), ..at("x", "x") };
    assert_eq!(r.tick(5, gone.clone()).await, State::Unavailable("not available on this session".into()));
    assert!(r.all().is_empty());
    // It is asked again after a minute, not on every tick.
    let reads = r.fake.count("window");
    r.tick(5, gone).await;
    assert_eq!(r.fake.count("window"), reads, "the retry waits");
    assert_eq!(r.tick(61, at("code", "main.rs")).await, State::Recording);
    let no_idle = Scene { idle: Err("xprintidle is needed".into()), ..at("code", "main.rs") };
    r.tick(61, no_idle).await;
    assert_eq!(r.all().len(), 1, "without an idle time the sampler does not guess");
}

#[tokio::test]
async fn a_pause_survives_a_restart() {
    let mut r = Rig::new();
    r.engine.pause(r.now, None);
    let mut again = Engine::new(r.store.clone());
    assert!(again.paused_until(r.now).is_some(), "the engine of the next run is paused too");
    again.resume();
    assert!(Engine::new(r.store.clone()).paused_until(r.now).is_none());
}

#[test]
fn a_title_is_redacted_then_cut() {
    use super::scope::clean_title;
    let redact = |t: &str| t.replace("hunter2hunter2", "<redacted>");
    assert_eq!(clean_title("login hunter2hunter2 - Brave", 120, &redact), "login <redacted> - Brave");
    let long = format!("{} tail", "word ".repeat(80));
    let cut = clean_title(&long, 40, &redact);
    assert_eq!(cut.chars().count(), 40, "{cut}");
    assert!(cut.ends_with('\u{2026}'));
    assert_eq!(clean_title("a\u{1b}[31mb\nc", 40, &redact), "a[31mbc", "control characters go");
}
