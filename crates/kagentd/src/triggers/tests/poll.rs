//! The poll over time (triggers.md section 7): restarts, floods, the loop itself. On the fake `gh` of `github.rs`.

use super::github::{pull, reply, Hub};
use super::*;
use crate::triggers::source_github::Github;
use serde_json::json;

/// The daemon starts again and again: the calls of the hour still count, and what failed waits its time.
#[tokio::test]
async fn a_restart_neither_resets_the_calls_of_the_hour_nor_reads_a_failing_repository_again() {
    let h = Hub::new();
    h.gh.scene("not json", "", 0);
    h.t.poll(&h.github).await;
    assert_eq!(h.gh.calls().len(), 2, "the login and the reading that failed");
    let restart = || {
        let t = h.rig.boot();
        let github = Github::new(Arc::new(h.gh.runner()), t.calls.clone(), h.rig.now.lock().unwrap().to_utc());
        (t, github)
    };
    let (t, github) = restart();
    t.poll(&github).await;
    assert_eq!(h.gh.calls().len(), 2, "not before its time");
    assert!(t.view(&t.store.get(&h.id).unwrap())["poll"]["problem"].as_str().unwrap().contains("not understood"), "and the card still says why");
    // The clock was set back a day: it does not wait for a day.
    h.rig.pass(Duration::days(-1));
    let (t, github) = restart();
    t.poll(&github).await;
    assert_eq!(h.gh.calls().len(), 4, "the login and the reading, tried again");
    let (t, github) = restart();
    t.poll(&github).await;
    assert_eq!(h.gh.calls().len(), 4, "and then the usual wait");
    for _ in 0..80 {
        let (t, github) = restart();
        t.states.change(&h.id, |s| s.poll = None);
        t.poll(&github).await;
    }
    assert_eq!(h.gh.calls().len(), 120, "the calls before the restarts count");
    let (t, _) = restart();
    assert!(t.view(&t.store.get(&h.id).unwrap())["poll"]["problem"].as_str().unwrap().contains("120 calls"));
}

/// Strangers open what they like: the decisions the owner looks for stay in the list.
#[tokio::test]
async fn strangers_do_not_flush_the_list() {
    let (rig, max) = (Rig::new(), 200);
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    t.log.note(&id, *rig.now.lock().unwrap(), Word::DailyLimit, "20 runs were started today".into(), Some("k".into()), None);
    for n in 1..=max + 50 {
        let one = changed(&pr('a'), "number", n.into());
        for (field, value) in [("fork", json!(true)), ("stranger", json!(true)), ("title", json!("two\nlines"))] {
            t.handle(&id, &changed(&one, field, value), 0).await;
        }
    }
    let said = t.log.list(&id);
    assert_eq!(said.iter().map(|d| (d.decision, d.count)).collect::<Vec<_>>(), [(Word::DailyLimit, None), (Word::Filtered, Some(250)), (Word::Filtered, Some(250)), (Word::InvalidEvent, Some(250))]);
    assert_eq!(said[1].key.as_deref(), Some(changed(&pr('a'), "number", 250.into()).key().as_str()), "the last one");
    // Others are lines of their own; the same event again and again is one.
    for c in ['b', 'c', 'c', 'c'] {
        t.handle(&id, &changed(&pr(c), "bot", true.into()), 0).await;
    }
    let counts: Vec<Option<u32>> = t.log.list(&id)[4..].iter().map(|d| d.count).collect();
    assert_eq!(counts, [None, Some(3)]);
}

/// The loop itself: it reads by its own timer, looks again when it is woken, and starts the kept event.
#[tokio::test]
async fn the_loop_reads_and_starts_what_it_kept() {
    use crate::tasks::store::policy::Overlap;
    let h = Hub::new();
    h.t.store.replace(Trigger { policy: TriggerPolicy { overlap: Overlap::QueueOne, ..Default::default() }, ..h.t.store.get(&h.id).unwrap() }).unwrap();
    h.rig.fake.long.store(true, Ordering::SeqCst);
    let until = async |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..1000 {
            if done() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("not within ten seconds: {what}");
    };
    let read = |head: char| {
        h.gh.scene(&reply(&[pull(7, head, json!({}))]), "", 0);
        h.rig.pass(Duration::minutes(10));
        h.t.wake.notify_one();
    };
    h.gh.scene(&reply(&[pull(7, 'a', json!({}))]), "", 0);
    h.t.follow_github(Arc::new(h.gh.runner()));
    until("the first reading", &|| !h.t.states.get(&h.id).seen.is_empty()).await;
    read('b');
    until("a run", &|| h.rig.fake.starts() == 1).await;
    read('c');
    until("the kept event", &|| h.t.states.get(&h.id).queued.is_some()).await;
    h.rig.fake.end_all();
    h.t.wake.notify_one();
    until("its run", &|| h.rig.fake.starts() == 2).await;
    assert!(h.t.states.get(&h.id).queued.is_none());
}

/// The owner changes the source while a reading is handled: what was seen belongs to the old one.
#[tokio::test]
async fn a_trigger_that_changed_during_a_reading_keeps_nothing_of_it() {
    let h = Hub::new();
    h.read(&[pull(7, 'a', json!({}))]).await;
    let (t, id) = (h.t.clone(), h.id.clone());
    *h.rig.fake.at_start.lock().unwrap() = Some(Box::new(move || {
        let mut source = serde_json::to_value(github()).unwrap();
        source["labels"] = json!(["agent"]);
        t.store.replace(Trigger { source: serde_json::from_value(source).unwrap(), ..t.store.get(&id).unwrap() }).unwrap();
        t.states.change(&id, |s| *s = Default::default());
    }));
    h.read(&[pull(9, 'c', json!({"createdAt": "2026-06-15T12:05:00Z"})), pull(7, 'b', json!({}))]).await;
    assert_eq!(h.keys().len(), 1, "the next event of the reading meets the new filter");
    let state = h.t.states.get(&h.id);
    assert!(state.seen.is_empty() && state.polled_at.is_none() && state.poll.is_none(), "{state:?}");
}
