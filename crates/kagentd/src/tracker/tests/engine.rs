use super::*;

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
    use crate::tracker::scope::clean_title;
    let redact = |t: &str| t.replace("hunter2hunter2", "<redacted>");
    assert_eq!(clean_title("login hunter2hunter2 - Brave", 120, &redact), "login <redacted> - Brave");
    let long = format!("{} tail", "word ".repeat(80));
    let cut = clean_title(&long, 40, &redact);
    assert_eq!(cut.chars().count(), 40, "{cut}");
    assert!(cut.ends_with('\u{2026}'));
    assert_eq!(clean_title("a\u{1b}[31mb\nc", 40, &redact), "a[31mbc", "control characters go");
}
