//! The tickets the live speech model may not touch (factory.md section 4.1): work is handed off, a note stays its own.

use serde_json::Value;

use super::tool::input_of;
use super::tool_add::kind_of;
use super::{Kind, Tickets};

/// Whether this `tickets` call of the live model is work: `add` of a kind other than `note` (a project or done-when lines without a
/// kind mean `project`), or `update` of a ticket whose kind is not `note`. A legacy ticket (no kind) is never judged (section 3.1).
pub fn is_work(hub: &Tickets, input: &Value) -> bool {
    let Ok(i) = input_of(input.clone()) else { return false };
    match i.action.as_str() {
        "add" => kind_of(&i) != Kind::Note,
        "update" => i.key.as_deref().map(str::trim).and_then(|k| hub.get(k).ok()).is_some_and(|t| t.kind.is_some_and(|k| k != Kind::Note)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::sync::broadcast;

    use crate::tickets::{By, Create};

    #[test]
    fn work_is_an_add_or_update_of_a_kind_other_than_note() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, _rx) = broadcast::channel(16);
        let hub = Tickets::new(dir.path().join("tickets"), tx);
        let note = hub.create(Create { title: "call mum".into(), kind: Some(Kind::Note), ..Default::default() }, By::Agent).unwrap();
        let machine = hub.create(Create { title: "clean the cache".into(), kind: Some(Kind::Machine), done_when: vec!["under 1 GB".into()], ..Default::default() }, By::Agent).unwrap();
        let legacy = hub.create(Create { title: "old".into(), ..Default::default() }, By::Owner).unwrap();
        for (input, work) in [
            (json!({"action": "add", "title": "x"}), false),
            (json!({"action": "add", "title": "x", "kind": "note"}), false),
            (json!({"action": "add", "title": "x", "kind": "project"}), true),
            (json!({"action": "add", "title": "x", "kind": "machine"}), true),
            (json!({"action": "add", "title": "x", "kind": "self"}), true),
            (json!({"action": "add", "title": "x", "project": "KAgent"}), true),
            (json!({"action": "add", "title": "x", "done_when": ["it works"]}), true),
            (json!({"action": "update", "key": note.key, "note": "tomorrow"}), false),
            (json!({"action": "update", "key": machine.key, "state": "in_progress"}), true),
            (json!({"action": "update", "key": legacy.key, "title": "older"}), false),
            (json!({"action": "update", "key": "NO-1"}), false),
            (json!({"action": "close", "key": machine.key}), false),
            (json!({"action": "list"}), false),
        ] {
            assert_eq!(is_work(&hub, &input), work, "{input}");
        }
    }
}
