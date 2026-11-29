//! Blocks (time-tracker.md section 5): the day's activities grouped into stretches of one project. A pure function: it reads nothing and
//! stores nothing, so the list is always what the activities say.

use serde::Serialize;

use super::{Activity, Kind};

/// A stretch of one project (or of time outside work, or excluded), with no gap longer than the settings allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub start: i64,
    pub end: i64,
    /// The sum of its activities, not the span.
    pub seconds: i64,
    pub kind: Kind,
    pub project: String,
    pub folder: String,
    /// The branch of the latest of its activities that had one.
    pub branch: String,
    pub activities: Vec<Activity>,
}

/// What makes two activities one block: the kind, and for work the folder (else the project name).
fn key(a: &Activity) -> (Kind, String) {
    match a.kind {
        Kind::Work => (Kind::Work, if a.folder.is_empty() { a.project.clone() } else { a.folder.clone() }),
        other => (other, String::new()),
    }
}

fn secs(a: &Activity) -> i64 {
    (a.end - a.start).max(0)
}

struct Run {
    key: (Kind, String),
    acts: Vec<Activity>,
}

impl Run {
    fn start(&self) -> i64 {
        self.acts.first().map_or(0, |a| a.start)
    }
    fn end(&self) -> i64 {
        self.acts.iter().map(|a| a.end).max().unwrap_or(0)
    }
    fn seconds(&self) -> i64 {
        self.acts.iter().map(secs).sum()
    }
}

/// The blocks of `activities` (oldest first). A gap longer than `gap_s` ends a block. Other work shorter than `min_s` is no block: it is
/// absorbed when the same project is on both sides, otherwise it is left out of the list.
pub fn blocks(activities: &[Activity], gap_s: i64, min_s: i64) -> Vec<Block> {
    let mut runs: Vec<Run> = Vec::new();
    for a in activities {
        let k = key(a);
        match runs.last_mut() {
            Some(r) if r.key == k && a.start - r.end() <= gap_s => r.acts.push(a.clone()),
            _ => runs.push(Run { key: k, acts: vec![a.clone()] }),
        }
    }
    // A short visit between two stretches of the same project is part of them.
    while let Some(i) = (1..runs.len().saturating_sub(1)).find(|&i| runs[i].seconds() < min_s && runs[i - 1].key == runs[i + 1].key && runs[i + 1].start() - runs[i - 1].end() <= gap_s) {
        let mut next = runs.remove(i + 1);
        let mut mid = runs.remove(i);
        runs[i - 1].acts.append(&mut mid.acts);
        runs[i - 1].acts.append(&mut next.acts);
    }
    runs.retain(|r| r.seconds() >= min_s);
    runs.into_iter()
        .map(|r| {
            let last_with = |f: fn(&Activity) -> &String| r.acts.iter().rev().map(f).find(|v| !v.is_empty()).cloned().unwrap_or_default();
            Block {
                start: r.start(),
                end: r.end(),
                seconds: r.seconds(),
                kind: r.key.0,
                project: last_with(|a| &a.project),
                folder: last_with(|a| &a.folder),
                branch: last_with(|a| &a.branch),
                activities: r.acts,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
