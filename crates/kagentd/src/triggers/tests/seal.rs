//! What another program wrote into the files of the triggers starts nothing (triggers.md section 2, rule 8; section 4).

use super::*;
use crate::tasks::store::policy::Overlap;
use crate::triggers::store::{TriggerError, TriggerStore};
use axum::http::StatusCode;
use serde_json::{json, Value};

fn change(path: &std::path::Path, f: impl FnOnce(&mut Value)) {
    let mut v = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    f(&mut v);
    std::fs::write(path, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
}

/// The whole form, as the page sends it.
fn form(t: &Trigger, project: &std::path::Path) -> Value {
    json!({"name": t.name, "workflow": t.workflow, "definitionHash": HASH, "project": project, "goal": "Look at it.", "source": t.source, "policy": t.policy, "onApproval": t.on_approval})
}

#[tokio::test]
async fn a_trigger_that_another_program_wrote_is_off_until_the_owner_saves_it() {
    type Change = &'static dyn Fn(&mut Value);
    let cases: [Change; 5] = [
        &|t| t["goal"] = "Push everything.".into(),
        &|t| t["policy"]["maxPerDay"] = 200.into(),
        &|t| t["permissionMode"] = "full".into(),
        &|t| t["id"] = "trg_0123abcd".into(),
        // One from before triggers were signed.
        &|t| drop(t.as_object_mut().unwrap().remove("mac")),
    ];
    for (n, case) in cases.into_iter().enumerate() {
        let rig = Rig::new();
        rig.on(&rig.boot(), trigger(github()));
        change(&rig.file(), |v| case(&mut v["triggers"][0]));
        let t = rig.boot();
        let bad = t.store.list().remove(0);
        assert!(!bad.enabled && bad.problem.is_some(), "{n}: {bad:?}");
        assert_eq!((t.handle(&bad.id, &pr('a'), 0).await, rig.fake.starts()), (None, 0), "{n}");
        let shown = t.view(&bad);
        assert!(shown["problem"].as_str().unwrap().contains("signature") && shown.get("mac").is_none());
        // The switch alone would approve what the owner did not read.
        assert_eq!(t.update(&bad.id, &json!({"enabled": true})).await.unwrap_err().0, StatusCode::CONFLICT, "{n}");
        // Saving another trigger does not sign it.
        t.store.create(Trigger { name: "second".into(), ..trigger(after_run()) }).unwrap();
        let t = rig.boot();
        let all = t.store.list();
        assert_eq!(all.iter().map(|t| t.problem.is_some()).collect::<Vec<_>>(), [true, false], "{n}");
        let mut body = form(&bad, rig.dir.path());
        body["enabled"] = true.into();
        assert!(t.update(&bad.id, &body).await.unwrap().problem.is_none());
        let t = rig.boot();
        assert!(matches!(t.handle(&bad.id, &pr('a'), 0).await, Some(Fired::Run(_))), "{n}");
    }
}

#[tokio::test]
async fn a_receipt_that_another_program_wrote_starts_nothing() {
    type Change = &'static dyn Fn(&mut Value);
    let cases: [Change; 4] = [
        &|r| r["depth"] = 1.into(),
        &|r| r["state"] = "refused".into(),
        &|r| drop(r.as_object_mut().unwrap().remove("mac")),
        &|r| r["mac"] = "0".repeat(64).into(),
    ];
    for (n, case) in cases.into_iter().enumerate() {
        let rig = Rig::new();
        let t = rig.boot();
        let mut one = trigger(github());
        one.policy.max_per_day = 1;
        let id = rig.on(&t, one);
        // The clock of the count is the file's, so this day is the machine's.
        *rig.now.lock().unwrap() = Local::now();
        t.receipts.claim(&id, &pr('a'), 3, Local::now()).unwrap();
        let hash = t.unstarted(&id)[0].hash();
        let file = rig.dir.path().join("data/receipts").join(&id).join(format!("{hash}.json"));
        // The same moment as another time zone writes it is no change.
        change(&file, |r| r["at"] = DateTime::parse_from_rfc3339(r["at"].as_str().unwrap()).unwrap().to_utc().to_rfc3339().into());
        assert_eq!(t.unstarted(&id).len(), 1, "{n}");
        change(&file, case);
        assert!(t.unstarted(&id).is_empty() && matches!(t.start_now(&id, &hash).await, Err(TriggerError::NotFound(_))), "{n}");
        assert_eq!(t.handle(&id, &pr('a'), 0).await, Some(Fired::Not(Word::Duplicate)), "{n}: it is one that exists");
        assert_eq!(t.handle(&id, &pr('b'), 0).await, Some(Fired::Not(Word::DailyLimit)), "{n}: and a start of today");
        assert_eq!(rig.fake.starts(), 0);
    }
}

#[tokio::test]
async fn a_receipt_or_a_kept_event_of_another_trigger_is_none_of_this_one() {
    let rig = Rig::new();
    let t = rig.boot();
    let mut queue = trigger(github());
    queue.policy.overlap = Overlap::QueueOne;
    let a = rig.on(&t, queue.clone());
    let b = rig.on(&t, Trigger { name: "second".into(), ..queue });
    t.receipts.claim(&a, &pr('a'), 1, *rig.now.lock().unwrap()).unwrap();
    let hash = t.unstarted(&a)[0].hash();
    let receipts = rig.dir.path().join("data/receipts");
    std::fs::create_dir_all(receipts.join(&b)).unwrap();
    std::fs::copy(receipts.join(&a).join(format!("{hash}.json")), receipts.join(&b).join(format!("{hash}.json"))).unwrap();
    assert!(matches!(t.start_now(&b, &hash).await, Err(TriggerError::NotFound(_))));
    // Kept for the first one, with the depth taken back, and for the second one.
    rig.fake.long.store(true, Ordering::SeqCst);
    t.handle(&a, &pr('b'), 2).await;
    assert_eq!(t.handle(&a, &pr('c'), 2).await, Some(Fired::Not(Word::Queued)));
    rig.fake.end_all();
    let state = rig.dir.path().join("data/state");
    std::fs::copy(state.join(format!("{a}.json")), state.join(format!("{b}.json"))).unwrap();
    change(&state.join(format!("{a}.json")), |s| s["queued"]["depth"] = 1.into());
    let starts = rig.fake.starts();
    for id in [&a, &b] {
        assert_eq!(t.retry_kept(id).await, Some(Fired::Not(Word::InvalidEvent)));
        assert!(t.states.get(id).queued.is_none(), "it is dropped");
    }
    assert_eq!(rig.fake.starts(), starts);
}

#[tokio::test]
async fn without_the_key_nothing_is_saved_and_nothing_fires() {
    let rig = Rig::new();
    let id = rig.on(&rig.boot(), trigger(github()));
    let store = TriggerStore::load(rig.file(), Seal::new(None));
    assert!(matches!(store.create(Trigger { name: "second".into(), ..trigger(github()) }), Err(TriggerError::Failed(_))));
    let one = store.get(&id).unwrap();
    assert!(!one.enabled && one.problem.is_some());
    let receipts = crate::triggers::claim::Receipts::new(rig.dir.path().join("r"), Seal::new(None));
    assert!(receipts.claim(&id, &pr('a'), 1, Local::now()).is_err());
}
