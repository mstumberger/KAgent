//! The table of `decide` (automations.md section 10).

use chrono::TimeZone;

use super::*;

fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 23, 10, 0, 0).unwrap()
}

fn ago(minutes: i64) -> DateTime<Local> {
    now() - Duration::minutes(minutes)
}

fn due(minutes_late: i64, times: u32) -> Due {
    Due { slot: ago(minutes_late), on_time: Duration::minutes(5), times }
}

fn last(started: i64, finished: Option<i64>, failed: bool) -> Last {
    Last { started: ago(started), finished: finished.map(ago), failed }
}

fn policy(missed: Missed, overlap: Overlap, cooldown_sec: u32) -> Policy {
    Policy { missed, overlap, cooldown_sec, ..Default::default() }
}

/// A short name of a tick.
fn word(tick: &Tick) -> String {
    match tick {
        Tick::Start { caught_up: 0 } => "start".into(),
        Tick::Start { caught_up } => format!("catch {caught_up}"),
        Tick::Skip(word, _) => word.to_string(),
        Tick::Queue(_) => "queue".into(),
        Tick::Wait => "wait".into(),
    }
}

#[test]
fn every_combination_of_missed_overlap_and_cooldown() {
    use Missed::{CatchUpOne as C, Skip as M};
    use Overlap::{QueueOne as Q, Skip as O};
    // (missed, overlap, cooldown seconds, late?, running?, what comes of it). The last run started 10 minutes ago.
    let table = [
        (M, O, 0, false, false, "start"),
        (M, O, 0, false, true, "overlap"),
        (M, O, 0, true, false, "missed"),
        (M, O, 0, true, true, "missed"),
        (M, Q, 0, false, false, "start"),
        (M, Q, 0, false, true, "queue"),
        (M, Q, 0, true, false, "missed"),
        (M, Q, 0, true, true, "missed"),
        (C, O, 0, false, false, "start"),
        (C, O, 0, false, true, "overlap"),
        (C, O, 0, true, false, "catch 3"),
        (C, O, 0, true, true, "overlap"),
        (C, Q, 0, false, false, "start"),
        (C, Q, 0, false, true, "queue"),
        (C, Q, 0, true, false, "catch 3"),
        (C, Q, 0, true, true, "queue"),
        (M, O, 3600, false, false, "cooldown"),
        (M, O, 3600, false, true, "overlap"),
        (M, O, 3600, true, false, "missed"),
        (M, Q, 3600, false, false, "cooldown"),
        (M, Q, 3600, false, true, "queue"),
        (C, O, 3600, false, false, "cooldown"),
        (C, O, 3600, true, false, "cooldown"),
        (C, Q, 3600, true, false, "cooldown"),
        (M, O, 300, false, false, "start"),
    ];
    for (missed, overlap, cooldown, late, running, expected) in table {
        let tick = decide(now(), &due(if late { 30 } else { 0 }, 3), running.then_some("still going"), Some(&last(10, Some(9), false)), &policy(missed, overlap, cooldown), false);
        assert_eq!(word(&tick), expected, "{missed:?} {overlap:?} {cooldown} late={late} running={running}");
    }
}

#[test]
fn a_time_is_missed_only_after_its_grace() {
    let p = Policy::default();
    assert_eq!(word(&decide(now(), &due(5, 1), None, None, &p, false)), "start");
    assert_eq!(word(&decide(now(), &due(6, 1), None, None, &p, false)), "missed");
}

#[test]
fn catch_up_one_has_a_window_of_24_hours() {
    let p = policy(Missed::CatchUpOne, Overlap::Skip, 0);
    for (hours, expected) in [(23, "catch 1"), (24, "catch 1"), (25, "too_old")] {
        assert_eq!(word(&decide(now(), &due(hours * 60, 1), None, None, &p, false)), expected, "{hours} h");
    }
    assert_eq!(word(&decide(now(), &due(24 * 60 + 1, 1), None, None, &p, false)), "too_old", "one minute past the edge");
}

#[test]
fn cooldown_counts_from_the_start_or_the_finish() {
    // Started 40 minutes ago, finished 10 minutes ago; a pause of 30 minutes.
    let run = last(40, Some(10), false);
    let start = policy(Missed::Skip, Overlap::Skip, 1800);
    assert_eq!(word(&decide(now(), &due(0, 1), None, Some(&run), &start, false)), "start");
    let finish = Policy { cooldown_from: CooldownFrom::Finish, ..start };
    let Tick::Skip(Word::Cooldown, why) = decide(now(), &due(0, 1), None, Some(&run), &finish, false) else { panic!("cooling") };
    assert_eq!(why, "less than 30 min since the last run finished; free from Mon 10:20");
    // A run without a finish: `finish` means the time is not run.
    let going = last(40, None, false);
    assert_eq!(word(&decide(now(), &due(0, 1), None, Some(&going), &finish, false)), "cooldown");
    assert_eq!(word(&decide(now(), &due(0, 1), None, Some(&going), &start, false)), "start");
    assert_eq!(word(&decide(now(), &due(0, 1), None, None, &finish, false)), "start", "no run yet");
}

#[test]
fn a_failed_run_starts_a_cooldown_unless_it_does_not_count() {
    let run = last(10, Some(9), true);
    let counted = policy(Missed::Skip, Overlap::Skip, 3600);
    assert_eq!(word(&decide(now(), &due(0, 1), None, Some(&run), &counted, false)), "cooldown");
    let not = Policy { failed_counts: false, ..counted };
    assert_eq!(word(&decide(now(), &due(0, 1), None, Some(&run), &not, false)), "start");
    assert_eq!(word(&decide(now(), &due(0, 1), None, Some(&last(10, Some(9), false)), &not, false)), "cooldown", "a good run still does");
}

#[test]
fn a_kept_time_is_never_missed_and_waits_instead_of_being_dropped() {
    let p = policy(Missed::Skip, Overlap::QueueOne, 3600);
    let old = due(3 * 24 * 60, 1);
    assert_eq!(decide(now(), &old, Some("still going"), None, &p, true), Tick::Wait);
    assert_eq!(decide(now(), &old, None, Some(&last(10, Some(9), false)), &p, true), Tick::Wait);
    assert_eq!(decide(now(), &old, None, Some(&last(90, Some(80), false)), &p, true), Tick::Start { caught_up: 0 });
}

#[test]
fn the_policy_reads_both_spellings_and_refuses_what_it_does_not_know() {
    let camel: Policy = serde_json::from_value(serde_json::json!({"missed": "catch_up_one", "cooldownSec": 60, "cooldownFrom": "finish", "failedCounts": false})).unwrap();
    let snake: Policy = serde_json::from_value(serde_json::json!({"missed": "catch_up_one", "cooldown_sec": 60, "cooldown_from": "finish", "failed_counts": false})).unwrap();
    assert_eq!(camel, snake);
    assert_eq!(camel.overlap, Overlap::Skip, "a field left out has its default");
    assert_eq!(camel.describe(), "missed time: run once when possible; last run still going: skip this time; pause 1 min from the last finish (a failed run does not count)");
    assert_eq!(Policy::default().describe(), "missed time: skip it; last run still going: skip this time; no pause between runs");
    for bad in [serde_json::json!({"mised": "skip"}), serde_json::json!({"missed": "always"})] {
        assert!(serde_json::from_value::<Policy>(bad.clone()).is_err(), "{bad}");
    }
    assert!(Policy { cooldown_sec: MAX_COOLDOWN_SEC, ..Default::default() }.check().is_ok());
    assert!(Policy { cooldown_sec: MAX_COOLDOWN_SEC + 1, ..Default::default() }.check().unwrap_err().contains("604800"));
}
