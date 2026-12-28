//! How many runs start at once and whose session a run gets (moved from tasks/runner/tests.rs).

use super::*;

#[tokio::test]
async fn at_most_max_concurrent_agent_runs_at_once() {
    let r = rig();
    let a = add(&r, json!({"what": "a", "kind": "agent"}));
    let b = add(&r, json!({"what": "b", "kind": "agent"}));
    let c = add(&r, json!({"what": "c", "kind": "remind"}));
    for task in [&a, &b, &c] {
        r.store.request_run(&task.id).unwrap();
    }
    r.fake.holding.store(true, Ordering::SeqCst);
    // The limit is one: the first pass starts one agent task. A reminder is no turn, so
    // it does not wait for a slot.
    let first = r.store.claim(now(), 1);
    assert_eq!(first.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["agent", "remind"]);
    // The second agent task waits: a later pass does not start it while the first runs.
    assert!(r.store.claim(now(), 1).is_empty());
    assert_eq!(r.store.get(&b.id).unwrap().last_status, None, "not claimed");
    // The first run ends: the next pass starts the second.
    r.fake.holding.store(false, Ordering::SeqCst);
    r.fake.say(TurnStatus::Completed, "NOTHING");
    r.runner.run(&first[0], LONG).await;
    let second = r.store.claim(now(), 1);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].id, b.id);
    r.runner.run(&second[0], LONG).await;
    // With the limit at two, two agent tasks start in one pass.
    let d = add(&r, json!({"what": "d", "kind": "agent"}));
    for task in [&a, &d] {
        r.store.request_run(&task.id).unwrap();
    }
    assert_eq!(r.store.claim(now(), 2).len(), 2);
}

#[tokio::test]
async fn reuse_keeps_one_session_and_new_makes_one_per_run() {
    let r = rig();
    r.fake.say(TurnStatus::Completed, "NOTHING");
    let t = add(&r, json!({"what": "check", "kind": "agent", "session": "reuse"}));
    for _ in 0..2 {
        r.runner.run(&claimed(&r, &t), LONG).await;
    }
    let after = r.store.get(&t.id).unwrap();
    assert_eq!((r.fake.sessions.lock().unwrap().0, after.session_id.as_deref(), after.runs.iter().map(|run| run.session_id.clone()).collect::<Vec<_>>()), (1, Some("sess1"), vec![Some("sess1".to_string()), Some("sess1".to_string())]));
    let t = add(&r, json!({"what": "check", "kind": "agent"}));
    for _ in 0..2 {
        r.runner.run(&claimed(&r, &t), LONG).await;
    }
    assert_eq!(r.fake.sessions.lock().unwrap().0, 3, "a new session for each run");
    assert_eq!(r.store.get(&t.id).unwrap().session_id, None);
}
