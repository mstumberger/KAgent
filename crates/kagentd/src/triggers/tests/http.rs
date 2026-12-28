use super::*;
use axum::http::StatusCode;
use serde_json::json;

fn status(e: crate::server::HttpError) -> StatusCode {
    e.0
}

#[tokio::test]
async fn the_owner_approves_the_hash_that_was_shown_and_a_new_trigger_is_off() {
    let rig = Rig::new();
    let t = rig.boot();
    let project = rig.dir.path().to_string_lossy().to_string();
    let body = |hash: &str, more: serde_json::Value| {
        let mut b = json!({"name": "look", "workflow": "plan-only", "definitionHash": hash, "project": project, "goal": "Look.", "source": github()});
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b
    };
    assert_eq!(status(t.create(&body("old", json!({}))).await.unwrap_err()), StatusCode::CONFLICT);
    assert_eq!(status(t.create(&body(HASH, json!({"enabled": true}))).await.unwrap_err()), StatusCode::BAD_REQUEST, "no such field: it cannot be made on");
    assert_eq!(status(t.create(&body(HASH, json!({"project": "/no/such/folder"}))).await.unwrap_err()), StatusCode::BAD_REQUEST);
    let made = t.create(&body(HASH, json!({}))).await.unwrap();
    assert!(!made.enabled);
    // Another workflow is another approval.
    assert_eq!(status(t.update(&made.id, &json!({"workflow": "review-only"})).await.unwrap_err()), StatusCode::BAD_REQUEST);
    let elsewhere = tempfile::tempdir().unwrap();
    assert_eq!(status(t.update(&made.id, &json!({"project": elsewhere.path()})).await.unwrap_err()), StatusCode::BAD_REQUEST, "another project has another sandbox");
    assert_eq!(status(t.update(&made.id, &json!({"definitionHash": "old"})).await.unwrap_err()), StatusCode::CONFLICT);
    assert_eq!(status(t.update("trg_00000000", &json!({"enabled": true})).await.unwrap_err()), StatusCode::NOT_FOUND);
    let on = t.update(&made.id, &json!({"enabled": true, "goal": "Look again."})).await.unwrap();
    assert_eq!((on.enabled, on.goal.as_str(), on.definition_hash.as_str()), (true, "Look again.", HASH));
    // Deleted with everything it had.
    t.handle(&made.id, &pr('a'), 0).await;
    t.handle(&made.id, &pr('a'), 0).await;
    t.delete(&made.id).unwrap();
    assert!(t.receipts.list(&made.id).is_empty() && t.log.list(&made.id).is_empty() && t.store.list().is_empty());
}

/// The owner switches a trigger off while another save of it is on its way.
#[tokio::test]
async fn a_save_in_flight_does_not_undo_a_switch_off() {
    let rig = Rig::new();
    let t = rig.boot();
    let id = rig.on(&t, trigger(github()));
    let (other, name) = (t.clone(), id.clone());
    *rig.fake.at_look.lock().unwrap() = Some(Box::new(move || {
        other.store.replace(Trigger { enabled: false, ..other.store.get(&name).unwrap() }).unwrap();
    }));
    let saved = t.update(&id, &json!({"goal": "Look again.", "definitionHash": HASH})).await.unwrap();
    assert_eq!((saved.enabled, saved.goal.as_str()), (false, "Look again."));
    assert!(!t.store.get(&id).unwrap().enabled);
    // Another workflow was saved meanwhile: what was approved is not what would stand there.
    let (other, name) = (t.clone(), id.clone());
    *rig.fake.at_look.lock().unwrap() = Some(Box::new(move || {
        other.store.replace(Trigger { workflow: "review-only".into(), ..other.store.get(&name).unwrap() }).unwrap();
    }));
    assert_eq!(status(t.update(&id, &json!({"definitionHash": HASH})).await.unwrap_err()), StatusCode::CONFLICT);
}
