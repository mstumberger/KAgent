//! `waterfall`: spans on one time axis, children under their parent.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::{Map, Value};

use super::fields::{get, quoted, Checker};
use super::{Body, MAX_ID_CHARS, MAX_LABEL_CHARS, MAX_SPANS, MAX_TIME};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Us,
    Ms,
    S,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SpanStatus {
    Ok,
    Error,
    Cancelled,
    Running,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Span {
    pub id: String,
    pub name: String,
    pub start: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub status: SpanStatus,
}

const UNITS: [&str; 3] = ["us", "ms", "s"];
const STATUSES: [&str; 4] = ["ok", "error", "cancelled", "running"];

pub(super) fn check(c: &mut Checker, obj: &Map<String, Value>) -> Option<Body> {
    let unit = c.choice(obj, "unit", "unit", &UNITS, "one of").map(|u| match u {
        "us" => Unit::Us,
        "ms" => Unit::Ms,
        _ => Unit::S,
    });
    let items = c.list(obj, "spans", 1, MAX_SPANS);
    let mut spans = Vec::new();
    // Every id that is there, with its parent: the references are checked against all of them.
    let mut tree: Vec<(usize, String, Option<String>)> = Vec::new();
    let mut seen = HashSet::new();
    for (i, item) in items.iter().flatten().enumerate() {
        let path = format!("spans[{i}]");
        let Some(o) = c.object(item, &path, &["id", "name", "start", "end", "parent", "status"]) else { continue };
        let id = c.id(o, &path);
        let name = c.text(o, "name", &format!("{path}.name"), MAX_LABEL_CHARS);
        let status = match get(o, "status") {
            None => Some(SpanStatus::Ok),
            Some(_) => c.choice(o, "status", &format!("{path}.status"), &STATUSES, "one of").map(|s| match s {
                "error" => SpanStatus::Error,
                "cancelled" => SpanStatus::Cancelled,
                "running" => SpanStatus::Running,
                _ => SpanStatus::Ok,
            }),
        };
        let start = time(c, o, "start", &path, true);
        let end = time(c, o, "end", &path, false);
        if get(o, "end").is_none() && status.is_some_and(|s| s != SpanStatus::Running) {
            c.problem(format!("{path}.end: required; only a running span may leave it out"));
        }
        if let (Some(s), Some(e)) = (start, end) {
            if e < s {
                c.problem(format!("{path}.end: {e} is before start {s}"));
            }
        }
        let parent = match get(o, "parent") {
            None => None,
            Some(v) => match v.as_str() {
                Some(p) => Some(p.to_string()),
                None => {
                    c.problem(format!("{path}.parent: must be the id of a span"));
                    None
                }
            },
        };
        let Some(id) = id else { continue };
        c.unique(&mut seen, &id, &path);
        tree.push((i, id.clone(), parent.clone()));
        if let (Some(name), Some(status), Some(start)) = (name, status, start) {
            spans.push(Span { id, name, start, end, parent, status });
        }
    }
    parents(c, &tree);
    match (unit, items) {
        (Some(unit), Some(_)) => Some(Body::Waterfall { unit, spans }),
        _ => None,
    }
}

/// A number from 0 to [`MAX_TIME`], in the diagram's unit.
fn time(c: &mut Checker, o: &Map<String, Value>, key: &str, path: &str, required: bool) -> Option<f64> {
    let Some(v) = get(o, key) else {
        if required {
            c.problem(format!("{path}.{key}: required, a number from 0 in the unit"));
        }
        return None;
    };
    match v.as_f64() {
        Some(n) if (0.0..=MAX_TIME).contains(&n) => Some(n),
        _ => {
            c.problem(format!("{path}.{key}: must be a number from 0 to {MAX_TIME}, counted from the common zero of the spans, not a clock time"));
            None
        }
    }
}

/// Every parent names a span, and no chain of parents loops.
fn parents(c: &mut Checker, tree: &[(usize, String, Option<String>)]) {
    let mut of: HashMap<&str, Option<&str>> = HashMap::new();
    for (_, id, parent) in tree {
        of.entry(id.as_str()).or_insert(parent.as_deref());
    }
    for (i, _, parent) in tree {
        if let Some(p) = parent {
            if !of.contains_key(p.as_str()) {
                let cut: String = p.chars().take(MAX_ID_CHARS).collect();
                c.problem(format!("spans[{i}].parent: {} is not a span id", quoted(&cut)));
            }
        }
    }
    // Walk up from each span; a span seen twice on one walk closes a loop, which is named once.
    let mut settled: HashSet<&str> = HashSet::new();
    for (i, id, _) in tree {
        let mut path: Vec<&str> = Vec::new();
        let mut on_path: HashSet<&str> = HashSet::new();
        let mut at = Some(id.as_str());
        while let Some(here) = at {
            if settled.contains(here) {
                break;
            }
            if !on_path.insert(here) {
                let from = path.iter().position(|p| *p == here).unwrap_or(0);
                let mut names: Vec<String> = path[from..].iter().take(6).map(|p| quoted(p).trim_matches('"').to_string()).collect();
                names.push(quoted(here).trim_matches('"').to_string());
                c.problem(format!("spans[{i}].parent: the parent chain loops ({})", names.join(" -> ")));
                break;
            }
            path.push(here);
            at = of.get(here).copied().flatten();
        }
        settled.extend(path);
    }
}
