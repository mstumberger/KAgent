//! A parked run over a restart of the daemon (moved from park.rs).

use super::*;

#[tokio::test]
async fn a_parked_run_keeps_its_wake_up_over_a_restart() {
    let (w, fake) = coded_rig().await;
    fake.play(Play::Fail(LIMIT_AT_12));
    fake.play(Play::Report(&[], "finished after the restart"));
    w.model.script("Review T1: build the thing", vec![pass()]);
    let id = w.start("coded", "build the thing").await.id;
    w.until_state(&id, RunState::Parked).await;
    // The first engine's clock stays at 10:00, so only the new engine wakes the task.
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.tasks[0].state, run.tasks[0].park.as_ref().and_then(|p| p.until)), (RunState::Parked, TaskState::Parked, Some(hm("12:00:00"))));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(fake.started.lock().unwrap().len(), 1);
    *clock.lock().unwrap() = hm("12:01:30");
    until(10, "the new engine wakes it", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
    assert_eq!(fake.started.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_working_run_with_a_parked_task_comes_back_paused_with_the_park_intact() {
    let w = routed(Some("12:00:00")).await;
    w.model.script("Plan: two", vec![plan(&[("T1", &[], &[]), ("T2", &[], &[])])]);
    w.model.script("Implement T1: Title T1", vec![fail("429 quota"), say("T1 done")]);
    w.model.script("Implement T2: Title T2", vec![Step::Hold, say("T2 done")]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    w.model.script("Review T2: Title T2", vec![pass()]);
    let id = w.start("par2", "two").await.id;
    until(10, "T1 parked, T2 running", || w.run(&id).tasks.len() == 2 && w.run(&id).tasks[0].state == TaskState::Parked && w.running_workers(&id) == 1 && w.model.of("Implement T2: Title T2").len() == 1).await;
    assert_eq!(w.run(&id).state, RunState::Working, "T2 still works");
    let clock = Arc::new(Mutex::new(hm("10:30:00")));
    let second = restarted(&w, &clock);
    let run = second.get(&id).unwrap();
    assert_eq!((run.state, run.reason.as_str(), run.tasks[0].state), (RunState::Paused, "the daemon restarted", TaskState::Parked));
    assert_eq!(run.tasks[0].park.as_ref().and_then(|p| p.until), Some(hm("12:00:00")));
    second.continue_run(&id).await.unwrap();
    *clock.lock().unwrap() = hm("12:02:00");
    until(10, "both done on the new engine", || second.get(&id).is_some_and(|r| r.state == RunState::Done)).await;
}
