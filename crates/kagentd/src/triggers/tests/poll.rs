//! The poll over time (triggers.md section 7): restarts, floods, the loop itself. On the fake `gh` of `github.rs`.

use super::github::Hub;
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
