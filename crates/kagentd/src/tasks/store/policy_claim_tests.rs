//! What the claim of a pass does with a policy (automations.md section 10), with a fixed clock.

use chrono::TimeZone;
use serde_json::json;

use super::policy::{Last, Other, Word};
use super::*;

fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, day, hour, minute, 0).unwrap()
}

/// 10:00 on a Monday.
fn now() -> DateTime<Local> {
    at(23, 10, 0)
}

fn minutes(n: i64) -> DateTime<Local> {
    now() + Duration::minutes(n)
}

fn store() -> (Arc<TaskStore>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (TaskStore::load(dir.path(), broadcast::channel(256).0, TasksSection::default()), dir)
}

/// A reminder every `every` minutes from 10:00, with this policy.
fn task(store: &TaskStore, every: u32, policy: Value) -> String {
    let body = json!({"what": "x", "kind": "remind", "schedule": format!("every {every}m"), "policy": policy});
    store.add(TaskInput::parse(body).unwrap(), now()).unwrap().id
}

fn words(store: &TaskStore, id: &str) -> Vec<Word> {
    store.decisions(id).unwrap().into_iter().map(|d| d.decision).collect()
}

fn end(store: &TaskStore, id: &str, status: RunStatus, when: DateTime<Local>) {
    store.finish(id, status, "r", None, 60, when);
}

#[test]
fn a_task_without_a_policy_behaves_as_before() {
    let (store, _dir) = store();
    let id = task(&store, 30, Value::Null);
    let file = std::fs::read_to_string(store.data_dir().unwrap().join("tasks.json")).unwrap();
    assert!(!file.contains("policy") && !file.contains("decisions") && !file.contains("queuedSlot"), "{file}");
    // Late: missed, never replayed, and now also a decision.
    assert!(store.claim(minutes(30 + 6), 2).is_empty());
    let t = store.get(&id).unwrap();
    assert_eq!((t.last_status, t.last_result.as_deref()), (Some(RunStatus::Missed), Some("missed: the daemon was down or busy")));
    assert_eq!(words(&store, &id), [Word::Missed]);
}

#[test]
fn a_slot_during_a_running_run_is_recorded_as_overlap_not_missed() {
    let (store, _dir) = store();
    let id = task(&store, 10, json!({"failedCounts": false}));
    assert_eq!(store.claim(minutes(10), 2).len(), 1);
    // A policy is set: the next time that comes while the run goes is used up at once.
    assert!(store.claim(minutes(20), 2).is_empty());
    assert_eq!(words(&store, &id), [Word::Overlap]);
    let t = store.get(&id).unwrap();
    assert_eq!((t.last_status, t.next_run), (Some(RunStatus::Running), Some(minutes(30))), "the time is used up, the run is still shown");
    // Even when the pass comes long after the slot, it is not "missed".
    assert!(store.claim(minutes(45), 2).is_empty());
    assert_eq!(words(&store, &id), [Word::Overlap, Word::Overlap]);
    end(&store, &id, RunStatus::Ok, minutes(46));
    let t = store.get(&id).unwrap();
    assert!(t.runs.iter().all(|r| r.status == RunStatus::Ok), "{:?}", t.runs);
    assert_eq!(t.last_result.as_deref(), Some("r"));
}

#[test]
fn without_a_policy_a_slot_waits_while_the_run_goes_and_is_on_time() {
    let (store, _dir) = store();
    let id = task(&store, 10, Value::Null);
    store.claim(minutes(10), 2);
    assert!(store.claim(minutes(20), 2).is_empty());
    assert!(words(&store, &id).is_empty(), "nothing is decided yet");
    assert_eq!(store.get(&id).unwrap().next_run, Some(minutes(20)));
    end(&store, &id, RunStatus::Ok, minutes(23));
    assert_eq!(store.claim(minutes(23), 2).len(), 1, "it runs, as before there were policies");
    assert!(words(&store, &id).is_empty());
}

#[test]
fn without_a_policy_a_run_that_goes_past_the_grace_makes_the_slot_an_overlap() {
    let (store, _dir) = store();
    let id = task(&store, 10, Value::Null);
    store.claim(minutes(10), 2);
    assert!(store.claim(minutes(26), 2).is_empty());
    assert_eq!(words(&store, &id), [Word::Overlap]);
    end(&store, &id, RunStatus::Ok, minutes(27));
    assert!(store.claim(minutes(27), 2).is_empty());
    assert_eq!(store.get(&id).unwrap().last_status, Some(RunStatus::Ok), "never missed");
    // The same when the run ends between two passes: it went when the slot came.
    let id = task(&store, 10, Value::Null);
    store.claim(minutes(10), 2);
    store.finish(&id, RunStatus::Ok, "r", None, 16 * 60, minutes(26));
    assert!(store.claim(minutes(26), 2).iter().all(|t| t.id != id));
    assert_eq!(words(&store, &id), [Word::Overlap]);
    assert_eq!(store.get(&id).unwrap().last_status, Some(RunStatus::Ok));
}

#[test]
fn queue_one_runs_once_after_the_run_ends_and_keeps_at_most_one() {
    let (store, _dir) = store();
    let id = task(&store, 10, json!({"overlap": "queue_one"}));
    store.claim(minutes(10), 2);
    for n in [20, 30, 40] {
        assert!(store.claim(minutes(n), 2).is_empty(), "{n}");
    }
    assert_eq!(words(&store, &id), [Word::Queued, Word::Overlap, Word::Overlap]);
    assert_eq!(store.get(&id).unwrap().queued_slot, Some(minutes(20)));
    end(&store, &id, RunStatus::Ok, minutes(41));
    assert_eq!(store.claim(minutes(42), 2).len(), 1, "the kept time starts, however late");
    assert_eq!(store.get(&id).unwrap().queued_slot, None);
    end(&store, &id, RunStatus::Ok, minutes(43));
    assert!(store.claim(minutes(44), 2).is_empty(), "only one was kept");
    assert_eq!(words(&store, &id).len(), 3, "the start of the kept time is no new decision");
}

#[test]
fn a_kept_time_is_dropped_by_a_pause_a_new_schedule_or_another_policy() {
    for patch in [json!({"enabled": false}), json!({"done": true}), json!({"schedule": "every 2 hours"}), json!({"policy": {"overlap": "skip"}})] {
        let (store, _dir) = store();
        let id = task(&store, 10, json!({"overlap": "queue_one"}));
        store.claim(minutes(10), 2);
        store.claim(minutes(20), 2);
        store.update(&id, patch.clone(), minutes(21)).unwrap();
        assert_eq!(store.get(&id).unwrap().queued_slot, None, "{patch}");
    }
}

#[test]
fn a_one_off_kept_behind_a_run_by_hand_still_starts() {
    let (store, _dir) = store();
    let body = json!({"what": "x", "kind": "remind", "delayMinutes": 10, "policy": {"overlap": "queue_one"}});
    let id = store.add(TaskInput::parse(body).unwrap(), now()).unwrap().id;
    store.request_run(&id).unwrap();
    store.claim(minutes(1), 2);
    assert!(store.claim(minutes(10), 2).is_empty());
    end(&store, &id, RunStatus::Ok, minutes(12));
    assert_eq!(store.claim(minutes(13), 2).len(), 1);
    end(&store, &id, RunStatus::Ok, minutes(14));
    assert!(store.claim(minutes(15), 2).is_empty());
}

#[test]
fn catch_up_one_runs_once_for_three_missed_times_and_says_three() {
    let (store, _dir) = store();
    let id = task(&store, 60, json!({"missed": "catch_up_one"}));
    // Down from before 11:00 until 13:20: 11:00, 12:00 and 13:00 passed.
    assert_eq!(store.claim(minutes(200), 2).len(), 1);
    let d = &store.decisions(&id).unwrap()[0];
    assert_eq!((d.decision, d.count, d.slot, d.reason.as_str()), (Word::CaughtUp, Some(3), minutes(60), "one run for 3 missed times"));
    assert_eq!(store.get(&id).unwrap().next_run, Some(minutes(260)), "from now, an hour on");
    end(&store, &id, RunStatus::Ok, minutes(201));
    assert!(store.claim(minutes(202), 2).is_empty(), "one run, not three");
}

#[test]
fn catch_up_one_older_than_the_window_is_missed_and_too_old() {
    let (store, _dir) = store();
    let id = task(&store, 60, json!({"missed": "catch_up_one"}));
    assert!(store.claim(minutes(60 + 25 * 60), 2).is_empty());
    assert_eq!(words(&store, &id), [Word::TooOld]);
    assert_eq!(store.get(&id).unwrap().last_status, Some(RunStatus::Missed));
}

#[test]
fn a_cooldown_from_finish_skips_and_names_when_it_ends() {
    let (store, _dir) = store();
    let id = task(&store, 10, json!({"cooldownSec": 1500, "cooldownFrom": "finish"}));
    store.claim(minutes(10), 2);
    end(&store, &id, RunStatus::Ok, minutes(11));
    assert!(store.claim(minutes(20), 2).is_empty());
    let d = &store.decisions(&id).unwrap()[0];
    // The run started 10:10 and took 60 s: free at 10:36.
    assert_eq!((d.decision, d.reason.as_str()), (Word::Cooldown, "less than 25 min since the last run finished; free from Mon 10:36"));
    assert!(store.claim(minutes(30), 2).is_empty());
    assert_eq!(store.claim(minutes(40), 2).len(), 1);
}

#[test]
fn a_decision_is_made_once_per_time() {
    let (store, _dir) = store();
    let id = task(&store, 30, Value::Null);
    for n in 0..4 {
        store.claim(minutes(40) + Duration::seconds(15 * n), 2);
    }
    assert_eq!(words(&store, &id), [Word::Missed]);
}

#[test]
fn only_the_last_100_decisions_are_kept() {
    let (store, _dir) = store();
    let id = task(&store, 10, json!({"failedCounts": false}));
    store.claim(minutes(10), 2);
    for n in 2..=111 {
        store.claim(minutes(10 * n), 2);
    }
    let decisions = store.decisions(&id).unwrap();
    assert_eq!(decisions.len(), 100);
    assert_eq!((decisions[0].slot, decisions[99].slot), (minutes(10 * 12), minutes(10 * 111)));
}

#[test]
fn run_now_ignores_the_policy() {
    let (store, _dir) = store();
    let id = task(&store, 60, json!({"cooldownSec": 86400}));
    store.request_run(&id).unwrap();
    store.claim(now(), 2);
    end(&store, &id, RunStatus::Ok, minutes(1));
    store.request_run(&id).unwrap();
    assert_eq!(store.claim(minutes(2), 2).len(), 1, "inside the pause, and it runs");
    assert!(words(&store, &id).is_empty());
}

#[test]
fn a_workflow_run_that_goes_is_kept_or_left_to_the_starter() {
    let (store, _dir) = store();
    let schedule = crate::tasks::schedule::parse("every 30m", now()).unwrap().unwrap();
    store.set_workflow(Target::Workflow("night"), "g", "/p", schedule, None, now());
    let going = |final_: bool| -> HashMap<String, Other> {
        let going = (!final_).then(|| ("run_1".to_string(), "run_1 of this schedule is still going (working)".to_string()));
        let last = Some(Last { started: now(), finished: final_.then(|| minutes(50)), failed: false });
        [("task_wf_night".to_string(), Other { going, last })].into()
    };
    // Skip: the task is claimed, and the starter says why nothing starts.
    assert_eq!(store.claim_with(minutes(30), 2, &going(false)).len(), 1);
    end(&store, "task_wf_night", RunStatus::Ok, minutes(31));
    store.set_workflow_policy(Target::Workflow("night"), serde_json::from_value(json!({"overlap": "queue_one"})).unwrap());
    assert!(store.claim_with(minutes(60), 2, &going(false)).is_empty());
    let d = store.decisions("task_wf_night").unwrap().pop().unwrap();
    assert_eq!((d.decision, d.run.as_deref()), (Word::Queued, Some("run_1")));
    assert_eq!(store.claim_with(minutes(61), 2, &going(true)).len(), 1);
}

#[test]
fn a_builtin_task_refuses_a_policy() {
    let (store, _dir) = store();
    store.sync_builtin(Builtin { key: WEEKLY_HEALTH, id: WEEKLY_HEALTH_ID, title: "h", what: "w", kind: KIND_HEALTH, schedule: crate::tasks::schedule::parse("every monday 09:00", now()).unwrap().unwrap(), enabled: true }, now());
    let e = store.update(WEEKLY_HEALTH_ID, json!({"policy": {"missed": "catch_up_one"}}), now()).unwrap_err().to_string();
    assert!(e.contains("a built-in task changes only its switch"), "{e}");
    assert!(store.get(WEEKLY_HEALTH_ID).unwrap().policy.is_default());
}

#[test]
fn a_bad_policy_changes_nothing_and_an_old_record_loads() {
    let (store, _dir) = store();
    let id = task(&store, 10, Value::Null);
    for bad in [json!({"title": "new", "policy": {"cooldownSec": 604801}}), json!({"title": "new", "policy": {"nope": 1}})] {
        assert!(store.update(&id, bad.clone(), now()).is_err(), "{bad}");
    }
    let t = store.get(&id).unwrap();
    assert!(t.policy.is_default() && t.title == "x");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tasks.json"), serde_json::to_vec(&json!([{"id": "t1", "title": "t", "what": "w", "kind": "remind", "enabled": true, "createdAt": now().to_rfc3339()}])).unwrap()).unwrap();
    let old = TaskStore::load(dir.path(), broadcast::channel(4).0, TasksSection::default()).get("t1").unwrap();
    assert!(old.policy.is_default() && old.decisions.is_empty() && old.queued_slot.is_none());
}
