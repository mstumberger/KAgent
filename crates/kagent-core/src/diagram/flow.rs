//! `flow`: boxes and arrows (diagrams.md section 9.1). The model names them; where they stand is the page's layout.

use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Map, Value};

use super::fields::{get, quoted, Checker};
use super::{Body, MAX_EDGES, MAX_GROUPS, MAX_GROUP_CHARS, MAX_LABEL_CHARS, MAX_NODES, MAX_SUB_CHARS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Step,
    Start,
    Decision,
    Service,
    Store,
    External,
    Wait,
    Ok,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    pub kind: NodeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeKind {
    Normal,
    Async,
    Back,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub kind: EdgeKind,
}

pub(super) const NODE_KINDS: [&str; 9] = ["step", "start", "decision", "service", "store", "external", "wait", "ok", "fail"];
pub(super) const EDGE_KINDS: [&str; 4] = ["normal", "async", "back", "fail"];

pub(super) fn check(c: &mut Checker, obj: &Map<String, Value>) -> Option<Body> {
    let node_items = c.list(obj, "nodes", 1, MAX_NODES);
    // A flow may have no arrow at all, so a list that is not there is an empty one.
    let edge_items = match get(obj, "edges") {
        None => Some(Vec::new()),
        Some(_) => c.list(obj, "edges", 0, MAX_EDGES),
    };
    let mut nodes = Vec::new();
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let mut groups: Vec<String> = Vec::new();
    for (i, item) in node_items.iter().flatten().enumerate() {
        let path = format!("nodes[{i}]");
        let Some(o) = c.object(item, &path, &["id", "label", "sub", "kind", "group"]) else { continue };
        let id = c.id(o, &path);
        let label = c.text(o, "label", &format!("{path}.label"), MAX_LABEL_CHARS);
        let sub = c.optional_text(o, "sub", &format!("{path}.sub"), MAX_SUB_CHARS);
        let kind = node_kind(c, o, &path);
        let group = c.optional_text(o, "group", &format!("{path}.group"), MAX_GROUP_CHARS);
        if let Some(group) = &group {
            one_more_group(c, &mut groups, group, &path);
        }
        if let Some(id) = id {
            c.unique(&mut seen, &id, &path);
            ids.push(id.clone());
            if let (Some(label), Some(kind)) = (label, kind) {
                nodes.push(Node { id, label, sub, kind, group });
            }
        }
    }
    let mut edges = Vec::new();
    let mut loops = HashSet::new();
    for (i, item) in edge_items.iter().flatten().enumerate() {
        let path = format!("edges[{i}]");
        let Some(o) = c.object(item, &path, &["from", "to", "label", "kind"]) else { continue };
        let from = node_ref(c, o, "from", &path, &ids);
        let to = node_ref(c, o, "to", &path, &ids);
        let label = c.optional_text(o, "label", &format!("{path}.label"), MAX_LABEL_CHARS);
        let kind = edge_kind(c, o, &path);
        let (Some(from), Some(to)) = (from, to) else { continue };
        if from == to && !loops.insert(from.clone()) {
            c.problem(format!("{path}: a second arrow from {} to itself; at most one per node", quoted(&from)));
        }
        if let Some(kind) = kind {
            edges.push(Edge { from, to, label, kind });
        }
    }
    (node_items.is_some() && edge_items.is_some()).then_some(Body::Flow { nodes, edges })
}

fn node_kind(c: &mut Checker, o: &Map<String, Value>, path: &str) -> Option<NodeKind> {
    if get(o, "kind").is_none() {
        return Some(NodeKind::Step);
    }
    c.choice(o, "kind", &format!("{path}.kind"), &NODE_KINDS, "one of").map(|k| match k {
        "start" => NodeKind::Start,
        "decision" => NodeKind::Decision,
        "service" => NodeKind::Service,
        "store" => NodeKind::Store,
        "external" => NodeKind::External,
        "wait" => NodeKind::Wait,
        "ok" => NodeKind::Ok,
        "fail" => NodeKind::Fail,
        _ => NodeKind::Step,
    })
}

fn edge_kind(c: &mut Checker, o: &Map<String, Value>, path: &str) -> Option<EdgeKind> {
    if get(o, "kind").is_none() {
        return Some(EdgeKind::Normal);
    }
    c.choice(o, "kind", &format!("{path}.kind"), &EDGE_KINDS, "one of").map(|k| match k {
        "async" => EdgeKind::Async,
        "back" => EdgeKind::Back,
        "fail" => EdgeKind::Fail,
        _ => EdgeKind::Normal,
    })
}

/// Notes a group name; each new one past [`MAX_GROUPS`] is a problem, at the first node that has it.
fn one_more_group(c: &mut Checker, groups: &mut Vec<String>, group: &str, path: &str) {
    if groups.iter().any(|g| g == group) {
        return;
    }
    groups.push(group.to_string());
    if groups.len() > MAX_GROUPS {
        let used: Vec<String> = groups[..MAX_GROUPS].iter().map(|g| quoted(g)).collect();
        c.problem(format!("{path}.group: {} is group {}, at most {MAX_GROUPS} different ones; groups: {}", quoted(group), groups.len(), used.join(", ")));
    }
}

/// `from` or `to`: the id of a node.
fn node_ref(c: &mut Checker, o: &Map<String, Value>, key: &str, path: &str, ids: &[String]) -> Option<String> {
    let Some(value) = get(o, key) else {
        c.problem(format!("{path}.{key}: required, the id of a node"));
        return None;
    };
    match value.as_str() {
        Some(id) if ids.iter().any(|i| i == id) => Some(id.to_string()),
        said => {
            let said = said.map(quoted).unwrap_or_else(|| "this value".to_string());
            // No more than a diagram can hold: a far too long list of nodes must not make a far too long refusal.
            let names: Vec<String> = ids.iter().take(MAX_NODES).map(|i| quoted(i).trim_matches('"').to_string()).collect();
            c.problem(format!("{path}.{key}: {said} is not a node; nodes: {}", names.join(", ")));
            None
        }
    }
}

#[cfg(test)]
mod tests;
