//! `sequence`: actors across the top, messages between them in the order they happen.

use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Map, Value};

use super::fields::{quoted, Checker};
use super::{Body, MAX_ACTORS, MAX_LABEL_CHARS, MAX_MESSAGES, MAX_SUB_CHARS, MIN_ACTORS};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Actor {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    Call,
    Return,
    Async,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Message {
    pub from: String,
    pub to: String,
    pub label: String,
    pub kind: MessageKind,
}

const KINDS: [&str; 4] = ["call", "return", "async", "fail"];

pub(super) fn check(c: &mut Checker, obj: &Map<String, Value>) -> Option<Body> {
    let actor_items = c.list(obj, "actors", MIN_ACTORS, MAX_ACTORS);
    let message_items = c.list(obj, "messages", 1, MAX_MESSAGES);
    let mut actors = Vec::new();
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for (i, item) in actor_items.iter().flatten().enumerate() {
        let path = format!("actors[{i}]");
        let Some(o) = c.object(item, &path, &["id", "label", "sub"]) else { continue };
        let id = c.id(o, &path);
        let label = c.text(o, "label", &format!("{path}.label"), MAX_LABEL_CHARS);
        let sub = c.optional_text(o, "sub", &format!("{path}.sub"), MAX_SUB_CHARS);
        if let Some(id) = id {
            c.unique(&mut seen, &id, &path);
            ids.push(id.clone());
            if let Some(label) = label {
                actors.push(Actor { id, label, sub });
            }
        }
    }
    let mut messages = Vec::new();
    for (i, item) in message_items.iter().flatten().enumerate() {
        let path = format!("messages[{i}]");
        let Some(o) = c.object(item, &path, &["from", "to", "label", "kind"]) else { continue };
        let from = actor_ref(c, o, "from", &path, &ids);
        let to = actor_ref(c, o, "to", &path, &ids);
        let label = c.text(o, "label", &format!("{path}.label"), MAX_LABEL_CHARS);
        let kind = match super::fields::get(o, "kind") {
            None => Some(MessageKind::Call),
            Some(_) => c.choice(o, "kind", &format!("{path}.kind"), &KINDS, "one of").map(|k| match k {
                "return" => MessageKind::Return,
                "async" => MessageKind::Async,
                "fail" => MessageKind::Fail,
                _ => MessageKind::Call,
            }),
        };
        if let (Some(from), Some(to), Some(label), Some(kind)) = (from, to, label, kind) {
            messages.push(Message { from, to, label, kind });
        }
    }
    (actor_items.is_some() && message_items.is_some()).then_some(Body::Sequence { actors, messages })
}

/// `from` or `to`: the id of an actor.
fn actor_ref(c: &mut Checker, o: &Map<String, Value>, key: &str, path: &str, ids: &[String]) -> Option<String> {
    let Some(value) = super::fields::get(o, key) else {
        c.problem(format!("{path}.{key}: required, the id of an actor"));
        return None;
    };
    match value.as_str() {
        Some(id) if ids.iter().any(|i| i == id) => Some(id.to_string()),
        said => {
            let said = said.map(quoted).unwrap_or_else(|| "this value".to_string());
            let names: Vec<String> = ids.iter().map(|i| quoted(i).trim_matches('"').to_string()).collect();
            c.problem(format!("{path}.{key}: {said} is not an actor; actors: {}", names.join(", ")));
            None
        }
    }
}
