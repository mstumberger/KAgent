//! A restart, a clock set back and a data folder KAgent cannot write (pr-readiness.md sections 5.4 and 7), on the fake `gh` and a fake
//! clock: from documentation, not recorded.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};

use super::gh::fake::FakeGh;
use super::harness_tests::{start_time, H};
use super::settings::PrReadiness;
use super::store::{code, WatchState};
use super::{daemon_runner, CheckError, Deps, Readiness};
use crate::local_models::router_binary::Binary;

/// Drives the loop with the fake clock until `end`; the times of the readings (`pr view` calls). Fails instead of hanging when the
/// loop stops moving the clock.
async fn drive(h: &H, end: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let (mut polls, mut seen, mut rounds) = (Vec::new(), h.count("pr view"), 0);
    while h.now() < end {
        rounds += 1;
        assert!(rounds < 1000, "the loop spins at {}", h.now());
        let next = h.r.tick().await;
        if h.count("pr view") > seen {
            polls.push(h.now());
            seen = h.count("pr view");
        }
        match next {
            Some(t) if t > h.now() => *h.clock.lock().unwrap() = t,
            Some(_) => {}
            None => break,
        }
    }
    polls
}

#[tokio::test]
async fn a_data_folder_that_cannot_be_written_never_stops_the_daemon() {
    use std::os::unix::fs::PermissionsExt;
    let data = tempfile::Builder::new().prefix("kp-fix-").tempdir().unwrap();
    std::fs::set_permissions(data.path(), std::fs::Permissions::from_mode(0o555)).unwrap(); // not a program
    let fake = FakeGh::new("");
    let runner = daemon_runner(fake.source(), data.path().join("readiness/cwd"), Vec::new(), None);
    let Binary::Refused { why, .. } = runner.binary() else { panic!("the folder could not be made") };
    assert!(why.contains("could not make its own empty folder for it"), "{why}");
    let (tx, _rx) = tokio::sync::broadcast::channel(16);
    let deps = Deps {
        dir: data.path().join("readiness"),
        settings: Arc::new(|| PrReadiness { enabled: true, max_days: 7 }),
        events: tx,
        audit: None,
        runner: Arc::new(runner),
        clock: Arc::new(start_time),
    };
    let r = Readiness::new(deps);
    r.start_watch(H::new().new_watch("t1")).unwrap();
    r.tick().await;
    let w = r.watch_of("run_x", "t1").unwrap();
    assert_eq!(w.state, WatchState::Paused { code: code::GH_MISSING.into(), until: Some(start_time() + Duration::minutes(30)) });
    assert!(w.last_error.contains("could not make its own empty folder"), "the page's line says why: {}", w.last_error);
    assert_eq!(r.overview()["ghStatus"]["state"], "refused");
    assert!(r.overview()["ghStatus"]["why"].as_str().unwrap().contains("folder"));
    assert!(fake.calls().is_empty(), "no gh was started");
    std::fs::set_permissions(data.path(), std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
}

#[tokio::test]
async fn the_hours_calls_survive_a_restart() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    h.r.tick().await;
    let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(h.dir.path().join("readiness/watches.json")).unwrap()).unwrap();
    assert_eq!(file["callTimes"].as_array().unwrap().len(), 4, "a poll's calls are stored");
    h.advance(3601);
    {
        let mut g = h.r.inner.lock().unwrap();
        for i in 0..119 {
            g.pace.record(h.now() - Duration::seconds(119 - i));
        }
        h.r.persist(&mut g, h.now(), true);
    }
    let calls = h.gh.calls().len();
    let again = Readiness::new(h.deps());
    again.tick().await;
    assert_eq!(h.gh.calls().len(), calls, "119 of 120 used before the restart: no poll after it");
    let mut g = again.inner.lock().unwrap();
    assert_eq!(g.pace.used(h.now()), 119);
    assert!(g.pace.room_for(h.now(), 1), "one call is allowed");
    g.pace.record(h.now());
    assert!(!g.pace.room_for(h.now(), 1), "then none");
}

#[tokio::test]
async fn a_clock_set_back_a_day_reads_within_one_interval_and_never_spins() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(h.count("pr view"), 1);
    h.advance(-24 * 3600);
    let t0 = h.now();
    let next = h.r.tick().await.unwrap();
    assert!(next <= t0 + Duration::seconds(120), "due within one interval, not in a day: {next}");
    let Err(CheckError::Wait(s)) = h.r.check_now("run_x", "t1") else { panic!("read just now") };
    assert!(s <= 60, "a reading in the future counts as now: {s}");
    let polls = drive(&h, t0 + Duration::minutes(30)).await;
    assert!(polls.first().is_some_and(|p| *p - t0 <= Duration::seconds(120)), "{polls:?}");
    assert!(polls.windows(2).all(|p| p[1] - p[0] >= Duration::seconds(120)), "at most one reading per interval: {polls:?}");
    assert!((14..=16).contains(&polls.len()), "{}", polls.len());
}

#[tokio::test]
async fn calls_counted_before_a_clock_set_back_do_not_hold_the_cap_for_a_day() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    {
        let mut g = h.r.inner.lock().unwrap();
        for i in 0..120 {
            g.pace.record(h.now() - Duration::seconds(119 - i));
        }
    }
    h.advance(-24 * 3600);
    let t0 = h.now();
    let polls = drive(&h, t0 + Duration::hours(2)).await;
    let first = polls.first().copied();
    assert!(first.is_some_and(|p| p - t0 <= Duration::minutes(62)), "the cap frees within the hour, not in a day: {first:?}");
}
