use super::*;
use crate::tasks::store::policy::Overlap;
use crate::triggers::store::TriggerError;

const CASES: usize = 25;

#[tokio::test]
async fn the_same_event_twice_starts_one_run() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    let first = t.handle(&id, &pr('a'), 0).await.unwrap();
    assert!(matches!(first, Fired::Run(_)));
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Duplicate)));
    // Another start of the daemon knows it too.
    assert_eq!(rig.boot().handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Duplicate)));
    assert_eq!(rig.fake.starts(), 1);
    assert!(rig.fake.claimed_first.load(Ordering::SeqCst), "the receipt is on the disk, claimed, before the engine is asked");
    let of_first = t.log.list(&id).remove(0);
    assert_eq!((of_first.key, of_first.run.map(Fired::Run)), (Some(pr('a').key()), Some(first)), "the decision names the run it did start");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_passes_racing_on_one_key_start_one_run() {
    let rig = Rig::new();
    let a = rig.boot();
    let id = rig.on(&a, trigger(github()));
    // Two daemons over one folder share no lock: only the exclusive create stands between them.
    let b = rig.boot();
    for n in 0..CASES {
        let event = changed(&pr('a'), "number", (n + 1).into());
        let tasks: Vec<_> = [&a, &b, &a, &b].into_iter().map(|t| { let (t, id, event) = (t.clone(), id.clone(), event.clone()); tokio::spawn(async move { t.handle(&id, &event, 0).await }) }).collect();
        let mut runs = 0;
        for task in tasks {
            runs += usize::from(matches!(task.await.unwrap(), Some(Fired::Run(_))));
        }
        assert_eq!(runs, 1, "event {n}");
        rig.pass(Duration::days(1));
    }
    assert_eq!(rig.fake.starts(), CASES);
}

#[tokio::test]
async fn the_same_key_with_another_payload_is_refused_and_shown() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    t.handle(&id, &pr('a'), 0).await;
    let other = changed(&pr('a'), "title", "Another title".into());
    assert_eq!(t.handle(&id, &other, 0).await, Some(Fired::Not(Word::PayloadMismatch)));
    assert_eq!(rig.fake.starts(), 1);
    let shown = t.view(&t.store.get(&id).unwrap());
    assert_eq!(shown["mismatch"]["key"], pr('a').key());
    t.dismiss(&id).unwrap();
    assert!(t.view(&t.store.get(&id).unwrap())["mismatch"].is_null());
}

/// The process ends inside the start: the future is dropped where the engine was asked.
async fn crash(rig: &Rig, run_was_made: bool) -> String {
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    *rig.fake.dies.lock().unwrap() = Some(run_was_made);
    let event = pr('a');
    let gone = tokio::time::timeout(std::time::Duration::from_millis(50), t.handle(&id, &event, 0)).await;
    assert!(gone.is_err() && rig.fake.starts() == 1);
    *rig.fake.dies.lock().unwrap() = None;
    id
}

#[tokio::test]
async fn a_claimed_receipt_without_a_run_starts_nothing_at_restart() {
    let rig = Rig::new();
    let id = crash(&rig, false).await;
    let t = rig.boot();
    t.retry_kept(&id).await;
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Duplicate)), "the event again");
    assert_eq!(rig.fake.starts(), 1, "only the start that died");
    let shown = t.view(&t.store.get(&id).unwrap());
    assert_eq!((shown["unstarted"][0]["state"].as_str(), shown["unstarted"][0]["event"]["title"].as_str()), (Some("claimed"), Some("Fix the parser")));
}

#[tokio::test]
async fn a_crash_after_the_run_was_made_is_found_at_restart() {
    let rig = Rig::new();
    let id = crash(&rig, true).await;
    let t = rig.boot();
    let receipt = t.receipts.list(&id).remove(0);
    assert_eq!((receipt.state, receipt.run.as_deref()), (crate::triggers::claim::ReceiptState::Started, Some("run_00000001")));
    assert!(t.unstarted(&id).is_empty() && rig.fake.starts() == 1);
}

#[tokio::test]
async fn start_now_on_a_claimed_receipt_starts_once() {
    let rig = Rig::new();
    let id = crash(&rig, false).await;
    let t = rig.boot();
    let hash = t.unstarted(&id)[0].hash();
    // Not past the approval.
    *rig.fake.now_is.lock().unwrap() = Ok(seen("h2"));
    assert!(matches!(t.start_now(&id, &hash).await, Err(TriggerError::Conflict(_))));
    *rig.fake.now_is.lock().unwrap() = Ok(seen(HASH));
    let (a, b) = tokio::join!(t.start_now(&id, &hash), t.start_now(&id, &hash));
    assert!(a.is_ok() && matches!(b, Err(TriggerError::Conflict(_))), "{a:?} {b:?}");
    assert_eq!(rig.fake.starts(), 2, "the one that died and the owner's");
    assert!(matches!(t.start_now(&id, "../x").await, Err(TriggerError::NotFound(_))));
}

#[tokio::test]
async fn start_now_starts_nothing_from_a_receipt_that_was_changed() {
    let rig = Rig::new();
    let id = crash(&rig, false).await;
    let t = rig.boot();
    let mut receipt = t.unstarted(&id).remove(0);
    let hash = receipt.hash();
    receipt.event = changed(&receipt.event, "title", "Another".into());
    t.receipts.save(&id, &receipt).unwrap();
    assert!(matches!(t.start_now(&id, &hash).await, Err(TriggerError::Conflict(_))));
    assert_eq!(rig.fake.starts(), 1);
}

#[tokio::test]
async fn a_changed_definition_starts_nothing() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    *rig.fake.now_is.lock().unwrap() = Ok(seen("h2"));
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::DefinitionChanged)));
    *rig.fake.now_is.lock().unwrap() = Err("there is no workflow 'plan-only'".into());
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::NotUsable)));
    assert_eq!(rig.fake.starts(), 0);
    assert!(t.receipts.list(&id).is_empty(), "nothing was claimed, so the event is not used up");
    // The switch is no approval.
    *rig.fake.now_is.lock().unwrap() = Ok(seen("h2"));
    t.update(&id, &serde_json::json!({"enabled": false})).await.unwrap();
    t.update(&id, &serde_json::json!({"enabled": true})).await.unwrap();
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::DefinitionChanged)));
    t.update(&id, &serde_json::json!({"definitionHash": "h2"})).await.unwrap();
    assert!(matches!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Run(_))));
}

#[tokio::test]
async fn an_event_that_is_not_valid_starts_nothing() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    for (field, value) in [("branch", "a..b"), ("author", "x;id"), ("title", "two\nlines")] {
        assert_eq!(t.handle(&id, &changed(&pr('a'), field, value.into()), 0).await, Some(Fired::Not(Word::InvalidEvent)));
        let last = t.log.list(&id).pop().unwrap();
        assert!(last.reason.contains(field) && !last.reason.contains(value) && last.key.is_none(), "{last:?}");
    }
    assert_eq!(rig.fake.starts(), 0);
}

#[tokio::test]
async fn a_chain_stops_at_depth_three() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(after_run()));
    let ended = |n: u32| Event::Run { run: format!("run_{n}"), workflow: "plan-only".into(), outcome: Outcome::Done, project: "/tmp".into(), title: "t".into() };
    for depth in 0..3 {
        assert!(matches!(t.handle(&id, &ended(depth), depth).await, Some(Fired::Run(_))));
    }
    assert_eq!(t.handle(&id, &ended(3), 3).await, Some(Fired::Not(Word::ChainLimit)));
    let depths: Vec<u32> = rig.fake.asked.lock().unwrap().iter().map(|(_, d)| *d).collect();
    assert_eq!(depths, [1, 2, 3]);
}

#[tokio::test]
async fn the_daily_limit_is_a_decision() {
    let rig = Rig::new();
    let t = rig.boot();
    let mut two = trigger(github());
    two.policy.max_per_day = 2;
    let id = rig.on(&t, two);
    for c in ['a', 'b'] {
        assert!(matches!(t.handle(&id, &pr(c), 0).await, Some(Fired::Run(_))));
    }
    assert_eq!(t.handle(&id, &pr('c'), 0).await, Some(Fired::Not(Word::DailyLimit)));
    assert_eq!((rig.fake.starts(), rig.words(&t, &id)), (2, vec![Word::DailyLimit]));
    rig.pass(Duration::days(1));
    assert!(matches!(t.handle(&id, &pr('c'), 0).await, Some(Fired::Run(_))), "the next day, and the event was not used up");
}

#[tokio::test]
async fn cooldown_and_overlap_use_the_schedule_rules() {
    let rig = Rig::new();
    rig.fake.long.store(true, Ordering::SeqCst);
    let t = rig.boot();
    let mut one = trigger(github());
    (one.policy.overlap, one.policy.cooldown_sec) = (Overlap::Skip, 600);
    let id = rig.on(&t, one);
    assert!(matches!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Run(_))));
    assert_eq!(t.handle(&id, &pr('b'), 0).await, Some(Fired::Not(Word::Overlap)));
    rig.fake.end_all();
    rig.pass(Duration::seconds(60));
    assert_eq!(t.handle(&id, &pr('c'), 0).await, Some(Fired::Not(Word::Cooldown)));
    rig.pass(Duration::seconds(600));
    assert!(matches!(t.handle(&id, &pr('d'), 0).await, Some(Fired::Run(_))));
    assert_eq!(rig.words(&t, &id), [Word::Overlap, Word::Cooldown]);
}

#[tokio::test]
async fn one_event_waits_for_the_last_run_and_starts_once() {
    let rig = Rig::new();
    rig.fake.long.store(true, Ordering::SeqCst);
    let t = rig.boot();
    let mut kept = trigger(github());
    kept.policy.overlap = Overlap::QueueOne;
    let id = rig.on(&t, kept);
    t.handle(&id, &pr('a'), 0).await;
    assert_eq!(t.handle(&id, &pr('b'), 0).await, Some(Fired::Not(Word::Queued)));
    assert_eq!(t.handle(&id, &pr('c'), 0).await, Some(Fired::Not(Word::Overlap)), "one, not two");
    assert_eq!(t.retry_kept(&id).await, None, "the run still goes");
    rig.fake.end_all();
    let t = rig.boot();
    assert!(matches!(t.retry_kept(&id).await, Some(Fired::Run(_))), "it outlives a restart");
    assert_eq!((t.retry_kept(&id).await, rig.fake.starts()), (None, 2));
    // Switched off: what waited is dropped.
    assert_eq!(t.handle(&id, &pr('d'), 0).await, Some(Fired::Not(Word::Queued)));
    t.update(&id, &serde_json::json!({"enabled": false})).await.unwrap();
    t.update(&id, &serde_json::json!({"enabled": true})).await.unwrap();
    rig.fake.end_all();
    assert_eq!((t.retry_kept(&id).await, rig.fake.starts()), (None, 2));
}

#[tokio::test]
async fn a_refused_start_is_a_decision_and_waits_for_the_owner() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    *rig.fake.refuse.lock().unwrap() = Some("two runs are going".into());
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Refused)));
    *rig.fake.refuse.lock().unwrap() = None;
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Duplicate)));
    let waits = t.unstarted(&id);
    assert_eq!(waits[0].reason.as_deref(), Some("two runs are going"));
    t.start_now(&id, &waits[0].hash()).await.unwrap();
    assert!(t.unstarted(&id).is_empty());
}

#[tokio::test]
async fn a_receipt_that_cannot_be_written_starts_nothing() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    std::fs::create_dir_all(rig.dir.path().join("data")).unwrap();
    std::fs::write(rig.dir.path().join("data/receipts"), "a file where the folder should be").unwrap();
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Refused)));
    assert_eq!(rig.fake.starts(), 0);
}

#[tokio::test]
async fn a_trigger_that_is_off_or_deleted_does_nothing() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = t.store.create(trigger(github())).unwrap().id;
    assert_eq!(t.handle(&id, &pr('a'), 0).await, None);
    assert!(t.log.list(&id).is_empty());
    t.delete(&id).unwrap();
    assert_eq!(t.handle(&id, &pr('a'), 0).await, None);
    assert_eq!(rig.fake.starts(), 0);
}

/// Start now is past the policy and past nothing else.
#[tokio::test]
async fn start_now_tests_the_switch_the_filters_and_the_depth() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    let now = *rig.now.lock().unwrap();
    let hash_of = |event: &Event, depth: u32| {
        t.receipts.claim(&id, event, depth, now).unwrap();
        kagent_core::workflow::event::sha256_hex(event.key().as_bytes())
    };
    let (good, deep) = (hash_of(&pr('a'), 3), hash_of(&pr('b'), 4));
    let fork = hash_of(&changed(&pr('c'), "fork", true.into()), 1);
    let conflict = async |hash: &str, words: &str| {
        let e = t.start_now(&id, hash).await.unwrap_err();
        assert!(matches!(&e, TriggerError::Conflict(why) if why.contains(words)), "{words}: {e:?}");
    };
    conflict(&deep, "the chain ends here").await;
    conflict(&fork, "from a fork").await;
    t.update(&id, &serde_json::json!({"enabled": false})).await.unwrap();
    conflict(&good, "the trigger is off").await;
    let mut source = serde_json::to_value(github()).unwrap();
    source["labels"] = serde_json::json!(["agent"]);
    t.update(&id, &serde_json::json!({"enabled": true, "source": source})).await.unwrap();
    conflict(&good, "it has none of the labels").await;
    assert_eq!(rig.fake.starts(), 0);
    t.update(&id, &serde_json::json!({"source": github()})).await.unwrap();
    t.start_now(&id, &good).await.unwrap();
    assert_eq!(rig.fake.asked.lock().unwrap()[0].1, 3, "with the depth of the receipt");
}

#[tokio::test]
async fn a_kept_event_is_let_go_only_when_its_receipt_is_on_the_disk() {
    let rig = Rig::new();
    rig.fake.long.store(true, Ordering::SeqCst);
    let t = rig.boot();
    let mut queue = trigger(github());
    queue.policy.overlap = Overlap::QueueOne;
    let id = rig.on(&t, queue);
    t.handle(&id, &pr('a'), 0).await;
    t.handle(&id, &pr('b'), 0).await;
    rig.fake.end_all();
    let (folder, aside) = (rig.dir.path().join("data/receipts").join(&id), rig.dir.path().join("aside"));
    std::fs::rename(&folder, &aside).unwrap();
    std::fs::write(&folder, "a file where the folder should be").unwrap();
    assert_eq!(t.retry_kept(&id).await, Some(Fired::Not(Word::Refused)));
    assert!(t.states.get(&id).queued.is_some() && rig.fake.starts() == 1, "it waits for a disk that can be written");
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&aside, &folder).unwrap();
    assert!(matches!(t.retry_kept(&id).await, Some(Fired::Run(_))));
    assert_eq!((t.retry_kept(&id).await, rig.fake.starts()), (None, 2));
}

#[tokio::test]
async fn a_run_whose_receipt_is_gone_is_not_started_again() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    let Some(Fired::Run(run)) = t.handle(&id, &pr('a'), 0).await else { panic!("the first") };
    std::fs::remove_dir_all(rig.dir.path().join("data/receipts")).unwrap();
    assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Duplicate)));
    assert_eq!((rig.fake.starts(), t.log.list(&id)[0].run.as_ref()), (1, Some(&run)));
}
