//! The pauses and the pace of the watches (pr-readiness.md section 7), on the fake `gh` and a fake clock: from documentation, not recorded.

use std::sync::Arc;

use super::harness_tests::H;
use super::poll::{backoff, ERRORS_PAUSE};
use super::store::{code, WatchState};
use super::CheckError;
use crate::local_models::router_binary::Binary;

fn paused(h: &H, task: &str) -> Option<String> {
    match h.watch_state(task).state {
        WatchState::Paused { code, .. } => Some(code),
        _ => None,
    }
}

#[tokio::test]
async fn errors_back_off_and_pause_at_twelve() {
    let mut h = H::new();
    h.put("prview", "", "boom", 1);
    h.watch("t1");
    for e in 1..ERRORS_PAUSE {
        h.r.tick().await;
        let w = h.watch_state("t1");
        assert_eq!((w.errors, w.next_at - h.now()), (e, backoff(e)), "after {e} errors");
        h.advance(backoff(e).num_seconds());
    }
    assert!(backoff(1) < backoff(2) && backoff(9) == chrono::Duration::minutes(30), "doubling, then at most 30 minutes");
    assert!(h.notices().is_empty());
    h.r.tick().await;
    assert_eq!(paused(&h, "t1").as_deref(), Some(code::ERRORS));
    let n = h.notices();
    assert!(n.len() == 1 && n[0].contains("after 12 tries"), "{n:?}");
    let calls = h.gh.calls().len();
    h.advance(24 * 3600);
    assert!(h.r.tick().await.is_some(), "only the time limit is left to wait for");
    assert_eq!(h.gh.calls().len(), calls, "a paused watch is not read");
    h.put("prview", include_str!("fixtures/view_merged.json"), "", 0);
    h.advance(-24 * 3600 + 1);
    h.r.check_now("run_x", "t1").unwrap();
    h.r.tick().await;
    assert!(h.watch_state("t1").state == WatchState::Ended { code: code::MERGED.into() }, "Check now goes on");
}

#[tokio::test]
async fn rate_limited_pauses_every_watch_until_reset() {
    let mut h = H::new();
    h.all_ok();
    h.watch("t1");
    h.watch("t2");
    h.put("prview", "", "API rate limit exceeded for user", 1);
    h.r.tick().await;
    assert_eq!((paused(&h, "t1").as_deref(), paused(&h, "t2").as_deref()), (Some(code::RATE_LIMITED), Some(code::RATE_LIMITED)));
    assert_eq!(h.notices().len(), 1, "once");
    let calls = h.gh.calls().len();
    h.advance(14 * 60);
    h.r.tick().await;
    assert_eq!(h.gh.calls().len(), calls, "no retry while limited");
    h.all_ok();
    h.advance(61);
    h.r.tick().await;
    assert!(h.count("pr view") > 1, "after 15 minutes it goes on");
    let n = h.notices();
    assert!(n.iter().any(|t| t.contains("works again")), "{n:?}");
    // The same limit again without a named reset waits twice as long.
    h.put("prview", "", "rate limit", 1);
    h.advance(121);
    h.r.tick().await;
    let WatchState::Paused { until: Some(u), .. } = h.watch_state("t1").state else { panic!("paused") };
    assert_eq!(u - h.now(), chrono::Duration::minutes(15), "a recovery starts the doubling again");
}

#[tokio::test]
async fn low_remaining_pauses_until_reset_at() {
    let h = H::new();
    h.all_ok();
    let reset = (h.now() + chrono::Duration::minutes(20)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let low = include_str!("fixtures/threads_none.json").replace("4990", "150").replace("2026-12-23T12:00:00Z", &reset);
    h.threads(&low);
    h.watch("t1");
    h.r.tick().await;
    let w = h.watch_state("t1");
    assert!(w.status.is_some(), "this reading is kept");
    assert_eq!(w.state, WatchState::Paused { code: code::RATE_LIMITED.into(), until: Some(h.now() + chrono::Duration::minutes(20)) });
}

#[tokio::test]
async fn not_logged_in_pauses_and_auth_status_is_tried_again_after_30_min() {
    let mut h = H::new();
    h.all_ok();
    h.put("authstatus", "", "", 1);
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(h.kinds(), ["auth status"], "no reading without a login");
    assert_eq!(paused(&h, "t1").as_deref(), Some(code::NOT_LOGGED_IN));
    assert!(h.notices()[0].contains("not logged in"));
    h.advance(29 * 60);
    h.r.tick().await;
    assert_eq!(h.kinds().len(), 1, "not before 30 minutes");
    h.put("authstatus", "", "", 0);
    h.advance(61);
    h.r.tick().await;
    assert_eq!(h.kinds()[1..], ["auth status", "pr view", "pr checks", "api graphql"]);
    assert!(h.notices().iter().any(|t| t.contains("works again")));
    // An exit 4 in the middle of a poll is a login problem too, and the login is asked again before the next reading.
    h.put("prview", "", "gh: To get started with GitHub CLI, please run: gh auth login", 4);
    h.advance(121);
    h.r.tick().await;
    assert_eq!(paused(&h, "t1").as_deref(), Some(code::NOT_LOGGED_IN));
}

#[tokio::test]
async fn a_config_dir_that_is_not_passed_is_named_instead_of_not_logged_in() {
    let mut h = H::with_env(vec![("GH_CONFIG_DIR".into(), "relative/gh".into())]);
    h.all_ok();
    h.put("authstatus", "", "", 1);
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(paused(&h, "t1").as_deref(), Some(code::NOT_LOGGED_IN));
    let n = h.notices();
    assert!(n.len() == 1 && n[0].contains("GH_CONFIG_DIR") && !n[0].contains("relative/gh"), "the reason, never the value: {n:?}");
    assert!(!n[0].contains("not logged in"), "{n:?}");
    let e = h.watch_state("t1").last_error;
    assert!(e.contains("GH_CONFIG_DIR") && !e.contains("relative/gh"), "the page's line too: {e}");
}

#[tokio::test]
async fn gh_missing_pauses_with_the_reason() {
    let mut h = H::with_source(Arc::new(|| Binary::Missing));
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(paused(&h, "t1").as_deref(), Some(code::GH_MISSING));
    assert_eq!(h.watch_state("t1").last_error, "gh is not installed");
    assert!(h.gh.calls().is_empty());
    let n = h.notices();
    assert!(n.len() == 1 && n[0].contains("cannot use gh"), "{n:?}");
    assert_eq!(h.r.overview()["ghStatus"]["state"], "missing");
}

#[tokio::test]
async fn three_not_found_end_the_watch() {
    let mut h = H::new();
    h.put("prview", "", "GraphQL: Could not resolve to a PullRequest with the number of 12.", 1);
    h.watch("t1");
    for _ in 0..2 {
        h.r.tick().await;
        assert!(h.watch_state("t1").state.active());
        h.advance(30 * 60);
    }
    h.r.tick().await;
    assert_eq!(h.watch_state("t1").state, WatchState::Ended { code: code::NOT_FOUND.into() });
    assert!(h.notices()[0].contains("not there for your gh login"));
}

#[tokio::test]
async fn check_now_waits_a_minute_and_a_paused_watch_goes_on() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(h.r.check_now("run_x", "t1").unwrap_err(), CheckError::Wait(60), "read just now");
    assert_eq!(h.r.check_now("run_x", "nope").unwrap_err(), CheckError::NoWatch);
    h.advance(61);
    let w = h.r.check_now("run_x", "t1").unwrap();
    assert_eq!(w.next_at, h.now(), "due at once");
    assert!(h.r.stop("run_x", "t1").is_some() && h.r.stop("run_x", "t1").is_none());
    assert_eq!(h.r.check_now("run_x", "t1").unwrap_err(), CheckError::NoWatch);
}

#[tokio::test]
async fn check_now_refuses_when_the_hours_calls_are_used() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    for i in 0..119 {
        h.r.inner.lock().unwrap().pace.record(h.now() - chrono::Duration::seconds(i));
    }
    let CheckError::Cap(until) = h.r.check_now("run_x", "t1").unwrap_err() else { panic!("the cap") };
    assert!(until > h.now());
    assert!(h.r.tick().await.is_some_and(|t| t >= until - chrono::Duration::seconds(1)), "no poll before the calls are free");
    assert!(h.gh.calls().is_empty());
}
