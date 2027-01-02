//! The difference between a flow and the owner's edit of it (diagrams.md section 13.5). The page has the same rules
//! (`web/src/components/diagram/edit/diff.ts`); both are tested against `scripts/fixtures/diagram-diff.json`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Edge, EdgeKind, Node, NodeKind};

/// One change in words. `under`: the wires that went with a removed box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under: Vec<String>,
}

fn change(text: String) -> Change {
    Change { text, under: Vec::new() }
}

fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn node_word(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Step => "step",
        NodeKind::Start => "start",
        NodeKind::Decision => "decision",
        NodeKind::Service => "service",
        NodeKind::Store => "store",
        NodeKind::External => "external",
        NodeKind::Wait => "wait",
        NodeKind::Ok => "ok",
        NodeKind::Fail => "fail",
    }
}

fn edge_word(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Normal => "normal",
        EdgeKind::Async => "async",
        EdgeKind::Back => "back",
        EdgeKind::Fail => "fail",
    }
}

/// How the boxes of one drawing are named: the label, and the id where another box has the same label.
struct Names<'a>(HashMap<&'a str, String>);

impl<'a> Names<'a> {
    fn of(nodes: &'a [Node]) -> Self {
        let mut used: HashMap<&str, usize> = HashMap::new();
        for n in nodes {
            *used.entry(n.label.as_str()).or_default() += 1;
        }
        Names(nodes.iter().map(|n| (n.id.as_str(), if used[n.label.as_str()] > 1 { format!("{} [{}]", quote(&n.label), n.id) } else { quote(&n.label) })).collect())
    }

    fn node(&self, id: &str) -> String {
        self.0.get(id).cloned().unwrap_or_else(|| quote(id))
    }

    /// `"A" -> "B"`, then the kind when it is not `normal`.
    fn ends(&self, e: &Edge) -> String {
        let kind = if e.kind == EdgeKind::Normal { String::new() } else { format!(" ({})", edge_word(e.kind)) };
        format!("{} -> {}{kind}", self.node(&e.from), self.node(&e.to))
    }

    fn wire(&self, e: &Edge) -> String {
        let label = e.label.as_deref().map(|l| format!(" labelled {}", quote(l))).unwrap_or_default();
        format!("{}{label}", self.ends(e))
    }
}

/// What changed in a box that is in both.
fn changed_fields(a: &Node, b: &Node) -> Vec<String> {
    let text = |v: &Option<String>| v.as_deref().map(quote).unwrap_or_else(|| "none".to_string());
    let mut out = Vec::new();
    if a.kind != b.kind {
        out.push(format!("kind {} -> {}", node_word(a.kind), node_word(b.kind)));
    }
    if a.sub != b.sub {
        out.push(format!("sub {} -> {}", text(&a.sub), text(&b.sub)));
    }
    if a.group != b.group {
        out.push(format!("group {} -> {}", text(&a.group), text(&b.group)));
    }
    out
}

/// What is not the default of an added box, in brackets; empty for a plain step.
fn extras(n: &Node) -> String {
    let mut out = Vec::new();
    if n.kind != NodeKind::Step {
        out.push(format!("kind {}", node_word(n.kind)));
    }
    if let Some(group) = &n.group {
        out.push(format!("group {}", quote(group)));
    }
    if let Some(sub) = &n.sub {
        out.push(format!("sub {}", quote(sub)));
    }
    if out.is_empty() { String::new() } else { format!(" ({})", out.join(", ")) }
}

enum Fate {
    /// The same in both, or gone with its box.
    Done,
    Open,
}

/// The changes that turn `before` into `after`, in the order of section 13.5. Empty: nothing changed.
pub fn diff(before: (&[Node], &[Edge]), after: (&[Node], &[Edge])) -> Vec<Change> {
    let (old_nodes, old_edges) = before;
    let (new_nodes, new_edges) = after;
    let (was, is) = (Names::of(old_nodes), Names::of(new_nodes));
    let old_ids: HashMap<&str, &Node> = old_nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let new_ids: HashSet<&str> = new_nodes.iter().map(|n| n.id.as_str()).collect();
    let mut old_fate: Vec<Fate> = old_edges.iter().map(|_| Fate::Open).collect();
    let mut new_fate: Vec<Fate> = new_edges.iter().map(|_| Fate::Open).collect();
    let mut out = Vec::new();

    for n in old_nodes.iter().filter(|n| !new_ids.contains(n.id.as_str())) {
        let mut under = Vec::new();
        for (i, e) in old_edges.iter().enumerate() {
            if matches!(old_fate[i], Fate::Open) && (e.from == n.id || e.to == n.id) {
                old_fate[i] = Fate::Done;
                under.push(format!("wire {}", was.wire(e)));
            }
        }
        let with = match under.len() {
            0 => String::new(),
            1 => " (and its 1 wire)".to_string(),
            k => format!(" (and its {k} wires)"),
        };
        out.push(Change { text: format!("removed node {}{with}", was.node(&n.id)), under });
    }
    for n in new_nodes {
        let Some(old) = old_ids.get(n.id.as_str()) else { continue };
        if old.label != n.label {
            out.push(change(format!("renamed node {} to {}", was.node(&n.id), is.node(&n.id))));
        }
        let fields = changed_fields(old, n);
        if !fields.is_empty() {
            out.push(change(format!("changed node {}: {}", is.node(&n.id), fields.join(", "))));
        }
    }
    for n in new_nodes.iter().filter(|n| !old_ids.contains_key(n.id.as_str())) {
        out.push(change(format!("added node {}{}", is.node(&n.id), extras(n))));
    }

    // Wires are the same by their ends and kind: first those with the same label, then the rest in order.
    let same = |a: &Edge, b: &Edge| a.from == b.from && a.to == b.to && a.kind == b.kind;
    for (j, b) in new_edges.iter().enumerate() {
        if let Some(i) = (0..old_edges.len()).find(|&i| matches!(old_fate[i], Fate::Open) && same(&old_edges[i], b) && old_edges[i].label == b.label) {
            old_fate[i] = Fate::Done;
            new_fate[j] = Fate::Done;
        }
    }
    let mut relabelled = Vec::new();
    for (j, b) in new_edges.iter().enumerate() {
        if matches!(new_fate[j], Fate::Done) {
            continue;
        }
        if let Some(i) = (0..old_edges.len()).find(|&i| matches!(old_fate[i], Fate::Open) && same(&old_edges[i], b)) {
            old_fate[i] = Fate::Done;
            new_fate[j] = Fate::Done;
            let label = |l: &Option<String>| l.as_deref().map(quote).unwrap_or_else(|| "none".to_string());
            relabelled.push(change(format!("changed wire {}: label {} -> {}", is.ends(b), label(&old_edges[i].label), label(&b.label))));
        }
    }
    let open = |fate: &Fate| matches!(fate, Fate::Open);
    out.extend(old_edges.iter().zip(&old_fate).filter(|(_, f)| open(f)).map(|(e, _)| change(format!("removed wire {}", was.wire(e)))));
    out.append(&mut relabelled);
    out.extend(new_edges.iter().zip(&new_fate).filter(|(_, f)| open(f)).map(|(e, _)| change(format!("added wire {}", is.wire(e)))));
    out
}

#[cfg(test)]
mod tests;
