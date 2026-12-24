//! The watches and the loop (pr-readiness.md sections 4 and 7), on the fake `gh` and a fake clock. The answers are from documentation,
//! not recorded: only a real login on a real repository shows what `gh` prints.

use super::harness_tests::{start_time, H, SHA};
use super::store::{code, WatchState};
use super::Readiness;

const OTHER_BRANCH: &str = include_str!("fixtures/view_other_branch.json");
const CROSS_REPO: &str = include_str!("fixtures/view_cross_repo.json");
const MERGED: &str = include_str!("fixtures/view_merged.json");
const DRAFT: &str = include_str!("fixtures/view_draft.json");
const CHECKS_FAIL: &str = include_str!("fixtures/checks_fail.json");
const CHECKS_PASS: &str = include_str!("fixtures/checks_pass.json");

fn ended(h: &H, task: &str, why: &str) -> bool {
    h.watch_state(task).state == WatchState::Ended { code: why.into() }
}

#[tokio::test]
async fn one_poll_is_three_calls_in_order_and_serial() {
    let mut h = H::new();
    h.all_ok();
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(h.kinds(), ["auth status", "pr view", "pr checks", "api graphql"], "the login first, then the three readings in order");
    h.advance(120);
    h.r.tick().await;
    assert_eq!(h.kinds().len(), 7, "the login is not asked again: three more calls");
    assert_eq!(&h.kinds()[4..], ["pr view", "pr checks", "api graphql"]);
    let w = h.watch_state("t1");
    assert_eq!(w.status.unwrap().verdict, super::verdict::Verdict::Ready);
    assert_eq!(h.notices().len(), 1, "ready is said once");
}

#[tokio::test]
async fn a_merged_pr_ends_after_one_call() {
    let mut h = H::new();
    h.view(MERGED);
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(h.kinds(), ["auth status", "pr view"], "no checks and no threads of a merged pull request");
    assert!(ended(&h, "t1", code::MERGED));
    let n = h.notices();
    assert_eq!(n.len(), 1);
    assert!(n[0].contains("was merged"), "{n:?}");
    assert!(h.audit_text().contains("\"state\":\"ended\"") && h.audit_text().contains("\"code\":\"merged\""));
}

#[tokio::test]
async fn the_first_reading_refuses_another_branch_or_a_fork() {
    for (text, name) in [(OTHER_BRANCH, "another branch"), (CROSS_REPO, "a fork")] {
        let mut h = H::new();
        h.view(text);
        h.watch("t1");
        h.r.tick().await;
        assert_eq!(h.kinds(), ["auth status", "pr view"], "{name}: nothing more is read");
        assert!(ended(&h, "t1", code::NOT_KAGENTS), "{name}");
        let n = h.notices();
        assert!(n.len() == 1 && n[0].contains("is not for KAgent's branch kagent/run_x/t1"), "{n:?}");
        assert!(!n[0].contains("someone-else"), "GitHub's branch name is not repeated");
    }
}

#[tokio::test]
async fn ready_notifies_once_and_not_again_on_the_next_poll() {
    let mut h = H::new();
    h.all_ok();
    h.watch("t1");
    for _ in 0..3 {
        h.r.tick().await;
        h.advance(121);
    }
    let n = h.notices();
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].contains("is ready to merge") && n[0].contains("KAgent does not merge it"));
}

#[tokio::test]
async fn blocked_then_ready_then_blocked_notifies_three_times() {
    let mut h = H::new();
    h.all_ok();
    h.watch("t1");
    for (checks, word) in [(CHECKS_FAIL, "is blocked"), (CHECKS_PASS, "is ready"), (CHECKS_FAIL, "is blocked")] {
        h.checks(checks);
        h.r.tick().await;
        let n = h.notices();
        assert!(n.len() == 1 && n[0].contains(word), "{word}: {n:?}");
        h.advance(121);
    }
    h.r.tick().await;
    assert!(h.notices().is_empty(), "the same blocked state is not said again");
}

#[tokio::test]
async fn waiting_never_notifies() {
    let mut h = H::new();
    h.all_ok();
    h.view(DRAFT);
    h.watch("t1");
    for _ in 0..3 {
        h.r.tick().await;
        h.advance(121);
    }
    assert!(h.notices().is_empty());
    assert_eq!(h.watch_state("t1").status.unwrap().verdict, super::verdict::Verdict::Waiting);
}

#[tokio::test]
async fn a_restart_does_not_repeat_a_notice() {
    let mut h = H::new();
    h.all_ok();
    h.watch("t1");
    h.r.tick().await;
    assert_eq!(h.notices().len(), 1);
    // A second Readiness over the same folder: the daemon started again.
    let again = Readiness::new(h.deps());
    assert_eq!(again.lines_for("run_x").len(), 1, "the watch came back from the file");
    h.advance(300);
    again.tick().await;
    assert!(h.notices().is_empty(), "the stored key says it was told");
    assert_eq!(again.watch_of("run_x", "t1").unwrap().notified, h.watch_state("t1").notified);
}

#[tokio::test]
async fn never_more_than_120_calls_an_hour_with_ten_watches() {
    let h = H::new();
    h.all_ok();
    for i in 1..=10 {
        h.watch(&format!("t{i}"));
    }
    assert_eq!(h.r.start_watch(h.new_watch("t11")), Err(super::StartError::TooMany));
    let end = start_time() + chrono::Duration::hours(2);
    let mut times: Vec<chrono::DateTime<chrono::Utc>> = Vec::new();
    let (mut seen, mut rounds) = (0, 0);
    while h.now() < end {
        // A bound on the rounds: a scheduler that stops waiting for the hour's calls fails this test instead of hanging it.
        rounds += 1;
        assert!(rounds < 10_000, "the loop does not move the clock at {}", h.now());
        let next = h.r.tick().await;
        let total = h.gh.calls().len();
        times.extend(std::iter::repeat_n(h.now(), total - seen));
        seen = total;
        match next {
            Some(t) if t > h.now() => *h.clock.lock().unwrap() = t,
            Some(_) => {}
            None => break,
        }
    }
    assert!(times.len() > 200, "the watches did read: {}", times.len());
    for t in &times {
        let in_hour = times.iter().filter(|x| **x <= *t && *t - **x < chrono::Duration::hours(1)).count();
        assert!(in_hour <= 120, "{in_hour} calls in the hour ending {t}");
    }
}

#[tokio::test]
async fn two_minutes_between_polls_at_least() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    let end = start_time() + chrono::Duration::minutes(30);
    let mut polls = Vec::new();
    let mut seen = 0;
    while h.now() < end {
        let next = h.r.tick().await;
        let n = h.count("pr view");
        if n > seen {
            polls.push(h.now());
            seen = n;
        }
        if let Some(t) = next.filter(|t| *t > h.now()) {
            *h.clock.lock().unwrap() = t;
        }
    }
    assert!(polls.len() >= 14, "{}", polls.len());
    assert!(polls.windows(2).all(|p| p[1] - p[0] >= chrono::Duration::seconds(120)), "{polls:?}");
}

#[tokio::test]
async fn the_time_limit_ends_it() {
    let mut h = H::new();
    h.all_ok();
    h.set.lock().unwrap().max_days = 1;
    h.watch("t1");
    h.r.tick().await;
    h.notices();
    h.advance(25 * 3600);
    let before = h.gh.calls().len();
    h.r.tick().await;
    assert!(ended(&h, "t1", code::TIME_LIMIT));
    assert_eq!(h.gh.calls().len(), before, "an ended watch is not read");
    let n = h.notices();
    assert!(n.len() == 1 && n[0].contains("after 1 days"), "{n:?}");
    assert!(h.r.tick().await.is_none(), "nothing left to wait for");
}

#[tokio::test]
async fn off_means_no_call_at_all_and_on_resumes() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    h.set_enabled(false);
    assert!(h.r.tick().await.is_none(), "off: no timer");
    assert!(h.gh.calls().is_empty());
    assert_eq!(h.watch_state("t1").state, WatchState::Paused { code: code::OFF.into(), until: None });
    h.advance(3600);
    h.r.tick().await;
    assert!(h.gh.calls().is_empty(), "still off");
    h.set_enabled(true);
    h.r.tick().await;
    assert_eq!(h.count("pr view"), 1, "on again: it goes on by itself");
    assert_eq!(h.watch_state("t1").state, WatchState::Watching);
}

#[tokio::test]
async fn idle_runs_no_timer() {
    let h = H::new();
    assert!(h.r.tick().await.is_none(), "no watch: no timer");
    h.all_ok();
    h.watch("t1");
    assert!(h.r.tick().await.is_some(), "a watch needs the next time");
    h.r.stop("run_x", "t1").unwrap();
    assert!(h.r.tick().await.is_none(), "a stopped watch: no timer");
}

#[tokio::test]
async fn the_store_survives_a_restart_and_a_bad_file_is_kept_aside() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    h.r.tick().await;
    let again = Readiness::new(h.deps());
    let w = again.watch_of("run_x", "t1").unwrap();
    assert_eq!(w.number.get(), 12);
    assert_eq!(w.status.unwrap().head, SHA);
    let file = h.dir.path().join("readiness/watches.json");
    for (i, junk) in ["not json {", "{\"schemaVersion\": 9, \"watches\": []}"].into_iter().enumerate() {
        std::fs::write(&file, junk).unwrap();
        let fresh = Readiness::new(h.deps());
        assert!(fresh.lines_for("run_x").is_empty(), "an unreadable file starts empty");
        let aside = if i == 0 { "watches.json.bad".to_string() } else { format!("watches.json.bad.{i}") };
        assert_eq!(std::fs::read_to_string(h.dir.path().join("readiness").join(aside)).unwrap(), junk, "kept aside, never deleted");
    }
}

#[tokio::test]
async fn the_audit_has_codes_never_githubs_words() {
    let mut h = H::new();
    h.put("prview", "", "SECRET-WORDS-123 could not resolve to a PullRequest", 1);
    h.watch("t1");
    for _ in 0..3 {
        h.r.tick().await;
        h.advance(30 * 60);
    }
    assert!(ended(&h, "t1", code::NOT_FOUND));
    let (audit, notes) = (h.audit_text(), h.notices().join("\n"));
    assert!(audit.contains("\"code\":\"notFound\"") && audit.contains("\"state\":\"watch\""));
    assert!(!audit.contains("SECRET-WORDS") && !notes.contains("SECRET-WORDS"), "GitHub's words never leave the page's error line");
    assert!(h.watch_state("t1").last_error.contains("SECRET-WORDS-123"), "the owner's page may show it, as text");
}

#[tokio::test]
async fn lines_for_never_runs_gh() {
    let h = H::new();
    h.all_ok();
    h.watch("t1");
    let line = h.r.lines_for("run_x");
    assert!(line.len() == 1 && line[0].contains("owner/repo #12") && line[0].contains("not read yet"), "{line:?}");
    assert!(h.r.lines_for("run_other").is_empty());
    assert!(h.gh.calls().is_empty(), "reading the stored lines starts nothing");
    h.r.tick().await;
    let calls = h.gh.calls().len();
    let line = h.r.lines_for("run_x");
    assert!(line[0].contains("is ready to merge") && line[0].contains("task t1") && line[0].contains("just now"), "{line:?}");
    h.advance(600);
    assert!(h.r.lines_for("run_x")[0].contains("10 min ago"));
    assert_eq!(h.gh.calls().len(), calls);
}

/// From gh's source (checks.go, read 2026-12-23), not recorded; exit 1 is UNVERIFIED.
const NO_REQUIRED: &str = "no required checks reported on the 'kagent/run_x/t1' branch\n";

#[tokio::test]
async fn no_required_checks_can_be_ready_and_says_so() {
    for msg in [NO_REQUIRED, "no checks reported on the 'kagent/run_x/t1' branch\n"] {
        let mut h = H::new();
        h.all_ok();
        h.put("prchecks", "", msg, 1);
        h.watch("t1");
        h.r.tick().await;
        let st = h.watch_state("t1").status.unwrap();
        assert_eq!(st.verdict, super::verdict::Verdict::Ready, "{msg:?}: {st:?}");
        assert!(st.notes.contains(&super::verdict::Note::NoRequiredChecks));
        let n = h.notices();
        assert!(n.len() == 1 && n[0].contains("ready to merge: it has no required checks"), "{n:?}");
        assert!(!n[0].contains("checks pass"), "never told checks passed: {n:?}");
        assert!(h.r.lines_for("run_x")[0].contains("no required checks"));
    }
}

#[tokio::test]
async fn any_other_failed_checks_reading_stays_unreadable() {
    for (out, err, code) in [("", "something else broke", 1), ("x", NO_REQUIRED, 1), ("", "no required checks reported on the 'x' branch; and more", 1)] {
        let h = H::new();
        h.all_ok();
        h.put("prchecks", out, err, code);
        h.watch("t1");
        h.r.tick().await;
        let st = h.watch_state("t1").status.unwrap();
        assert_eq!(st.verdict, super::verdict::Verdict::Waiting, "{err:?}");
        assert!(st.reasons.contains(&super::verdict::Reason::ChecksUnreadable), "{err:?}: {st:?}");
    }
    // Exit 8 (checks pending) is unchanged: its rows are read.
    let h = H::new();
    h.all_ok();
    h.put("prchecks", r#"[{"name":"ci","state":"IN_PROGRESS","bucket":"pending","workflow":"w"}]"#, "", 8);
    h.watch("t1");
    h.r.tick().await;
    let st = h.watch_state("t1").status.unwrap();
    assert!(st.reasons.contains(&super::verdict::Reason::ChecksPending { count: 1 }), "{st:?}");
}
