//! A limit that names no reset time: parked with no wake time, until the owner continues (moved from park.rs).

use super::*;

#[tokio::test]
async fn no_reset_time_parks_with_no_wake_time_and_never_wakes_by_itself() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail("usage limit reached: you have hit your limit"));
    fake.play(Play::Report(&[], "finished after Continue"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].park.as_ref().map(|p| p.until), run.parked_until), (TaskState::Parked, Some(None), None));
    assert!(run.reason.contains("no reset time known; press Continue"), "{}", run.reason);
    assert!(w.notices().iter().any(|n| n.contains("parked: usage limit, no reset time known; press Continue when the limit is over")), "{:?}", w.notices());
    // However far the clock goes, nothing wakes it.
    w.at("23:59:00");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!((w.run(&id).state, fake.started.lock().unwrap().len()), (RunState::Parked, 1));
    // Continue queues it again.
    w.engine.continue_parked(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].parks, fake.started.lock().unwrap().len()), (TaskState::Done, 1, 2));
}

#[tokio::test]
async fn a_subagent_limit_with_no_reset_time_parks_and_stop_fails_it_for_good() {
    let w = routed(None).await;
    w.model.script("Plan: g", vec![plan(&[("T1", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![fail("429 quota")]);
    let id = w.start("par2", "g").await.id;
    let run = w.until_state(&id, RunState::Parked).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].park.as_ref().map(|p| p.until)), (TaskState::Parked, Some(None)));
    w.engine.stop_run(&id).await.unwrap();
    let run = w.until_state(&id, RunState::Stopped).await;
    assert_eq!((run.tasks[0].state, run.tasks[0].park.is_some() && run.parked_until.is_some()), (TaskState::Stopped, false));
}

#[tokio::test]
async fn the_fourth_limit_with_no_reset_time_still_fails_the_task() {
    let (w, fake) = coded_rig().await;
    for _ in 0..4 {
        fake.play(Play::Fail("usage limit reached: you have hit your limit"));
    }
    let id = w.start("coded", "build the thing").await.id;
    for n in 1..=3u32 {
        until(10, "the park", || w.run(&id).state == RunState::Parked && w.run(&id).tasks[0].parks == n).await;
        w.engine.continue_parked(&id, None).unwrap();
    }
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.tasks[0].error.starts_with("usage limit again after 3 parks"), "{}", run.tasks[0].error);
}

#[tokio::test]
async fn a_task_parked_with_no_reset_time_survives_a_restart_and_starts_no_timer() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail("usage limit reached: you have hit your limit"));
    fake.play(Play::Report(&[], "finished after the restart"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.tasks[0].park.as_ref().map(|p| p.until)), (RunState::Parked, TaskState::Parked, Some(None)));
    // The injected clock goes a day on: no wake-up.
    *clock.lock().unwrap() = hm("23:00:00");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((second.get(&id).unwrap().state, fake.started.lock().unwrap().len()), (RunState::Parked, 1));
    second.continue_parked(&id, None).unwrap();
    until(10, "Continue on the new engine", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    assert_eq!(fake.started.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn without_continue_after_limit_or_when_late_only_the_owner_continues() {
    for late in [false, true] {
        let (w, fake) = coded_rig().await;
        if !late {
            w.engine.set_config(EngineConfig { continue_after_limit: false, ..w.engine.config() });
        }
        fake.play(Play::Fail(LIMIT_AT_12));
        fake.play(Play::Report(&[], "finished"));
        w.model.script("Review T1: build the thing", vec![pass()]);
        let id = w.start("coded", "build the thing").await.id;
        w.until_state(&id, RunState::Parked).await;
        // The setting is off, or the daemon looks 31 minutes after the reset: no wake-up by itself.
        w.at(if late { "12:31:00" } else { "13:00:00" });
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!((w.run(&id).state, fake.started.lock().unwrap().len()), (RunState::Parked, 1), "late={late}");
        w.engine.continue_run(&id).await.unwrap();
        w.until_state(&id, RunState::Done).await;
    }
}
