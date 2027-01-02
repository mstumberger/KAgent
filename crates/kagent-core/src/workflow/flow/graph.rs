//! The shape of a flow's graph (flows.md section 2.3): what can be reached, and the loop no edge limits. Pure.

use std::collections::{BTreeMap, BTreeSet};

use super::definition::FlowDefinition;

impl FlowDefinition {
    /// Every node an edge or more leads to from `id`; `id` itself only when a loop comes back to it.
    pub fn after(&self, id: &str) -> BTreeSet<&str> {
        self.walk(id, false)
    }

    /// Every node that leads to `id`.
    pub fn before(&self, id: &str) -> BTreeSet<&str> {
        self.walk(id, true)
    }

    fn walk(&self, id: &str, back: bool) -> BTreeSet<&str> {
        let (mut seen, mut open): (BTreeSet<&str>, Vec<&str>) = (BTreeSet::new(), vec![id]);
        while let Some(at) = open.pop() {
            for e in &self.edges {
                let (from, to) = if back { (&e.to, &e.from) } else { (&e.from, &e.to) };
                if from == at && seen.insert(to) {
                    open.push(to);
                }
            }
        }
        seen
    }

    /// A loop of edges without `max_rounds`: its nodes, the first one again at the end.
    pub(super) fn free_loop(&self) -> Option<Vec<&str>> {
        let mut next: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for e in self.edges.iter().filter(|e| e.max_rounds.is_none()) {
            next.entry(&e.from).or_default().push(&e.to);
        }
        let mut finished = BTreeSet::new();
        for n in &self.nodes {
            let mut path = Vec::new();
            if let Some(found) = search(n.id(), &next, &mut path, &mut finished) {
                return Some(found);
            }
        }
        None
    }
}

fn search<'a>(at: &'a str, next: &BTreeMap<&'a str, Vec<&'a str>>, path: &mut Vec<&'a str>, finished: &mut BTreeSet<&'a str>) -> Option<Vec<&'a str>> {
    if let Some(i) = path.iter().position(|p| *p == at) {
        let mut found = path[i..].to_vec();
        found.push(at);
        return Some(found);
    }
    if finished.contains(at) {
        return None;
    }
    path.push(at);
    for to in next.get(at).into_iter().flatten() {
        if let Some(found) = search(to, next, path, finished) {
            return Some(found);
        }
    }
    path.pop();
    finished.insert(at);
    None
}
