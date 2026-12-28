//! Tasks that remind and ask no model.

use super::*;

#[tokio::test]
async fn a_reminder_goes_to_its_channels() {
    let r = rig();
    let t = add(&r, json!({"title": "Electrician", "what": "Call the electrician", "kind": "remind", "deliver": ["desktop", "session"]}));
    r.runner.run(&claimed(&r, &t), LONG).await;
    let sent = r.sent.items();
    assert_eq!((sent[0].title.as_str(), sent[0].body.as_str(), sent[0].channels.clone()), ("Reminder: Electrician", "Call the electrician", vec![Channel::Desktop]));
    let after = r.store.get(&t.id).unwrap();
    assert_eq!((after.last_status, after.last_result.as_deref()), (Some(RunStatus::Ok), Some("reminded: Call the electrician")));
    assert_eq!(after.runs[0].session_id, None, "a reminder has no session");
    // Nothing to show on: the run is recorded, nothing is delivered.
    let quiet = add(&r, json!({"what": "silent", "kind": "remind", "deliver": ["session"]}));
    r.runner.run(&claimed(&r, &quiet), LONG).await;
    assert_eq!(r.sent.items().len(), 1);
    let telegram = add(&r, json!({"what": "far", "kind": "remind", "deliver": ["telegram"]}));
    r.runner.run(&claimed(&r, &telegram), LONG).await;
    assert_eq!(r.sent.items()[1].channels, vec![Channel::Telegram]);
}
