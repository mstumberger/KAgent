//! Factory flow part 2 (factory.md section 8.3): the check route and `missing` of a ticket are the store's rule.

use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::*;

#[test]
fn the_check_and_the_missing_of_a_ticket_are_the_stores_rule() {
    use super::http::{check, ticket_json};
    let item = |v: &Value| v["missing"].as_array().unwrap().iter().map(|m| m["item"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let c = check(&json!({})).unwrap();
    assert_eq!((c["ready"].as_bool(), item(&c)), (Some(true), vec![]), "no kind is a legacy ticket: ready");
    assert_eq!(check(&json!({"kind": "note"})).unwrap()["ready"], true);
    assert_eq!(item(&check(&json!({"kind": "project"})).unwrap()), ["project", "doneWhen"]);
    assert_eq!(item(&check(&json!({"kind": "project", "project": "/p/a"})).unwrap()), ["doneWhen"]);
    assert_eq!(item(&check(&json!({"kind": "machine"})).unwrap()), ["doneWhen"], "this computer needs no project");
    assert_eq!(item(&check(&json!({"kind": "self", "project": "/p/a", "doneWhen": ["  ", "it runs"]})).unwrap()), Vec::<String>::new());
    assert!(check(&json!({"kind": "project", "ready": true})).is_err(), "ready is never input");
    // A ticket carries what is missing, only while something is.
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = broadcast::channel(8);
    let hub = Tickets::new(dir.path().join("tickets"), tx);
    let legacy = hub.create(Create { title: "Old".into(), ..Default::default() }, By::Owner).unwrap();
    assert!(ticket_json(&legacy).get("missing").is_none());
    let (t, _) = hub.update(&legacy.key, Update { kind: Some(Kind::Project), state: Some(State::Backlog), ..Default::default() }, By::Owner).unwrap();
    let v = ticket_json(&t);
    assert_eq!((v["ready"].clone(), item(&v)), (json!(false), vec!["project".to_string(), "doneWhen".to_string()]));
    assert_eq!(v["missing"][1]["question"], "how will we know it worked? Give at least one line (done_when).");
}
