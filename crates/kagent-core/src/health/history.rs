//! The weekly history and its trend (docs/specs/health.md section 9.7): the last runs of the weekly check, kept in one small file,
//! and the pure comparison of the latest run with the one before it.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::weekly::Finding;

/// How many runs are kept.
pub const MAX_RUNS: usize = 12;
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub id: String,
    pub text: String,
    pub value: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub time: i64,
    pub findings: Vec<Point>,
    /// The areas this run could not read.
    #[serde(default)]
    pub unread: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    version: u32,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    New,
    Worse,
    Better,
    Same,
    Gone,
}

impl Change {
    pub fn word(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Worse => "worse",
            Self::Better => "better",
            Self::Same => "same",
            Self::Gone => "gone",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trend {
    pub id: String,
    pub text: String,
    pub change: Change,
    /// Unix seconds of the first run of the unbroken row.
    pub since: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<u64>,
}

/// The area a finding id belongs to, as `evaluate` names it in `NotRead`.
fn area(id: &str) -> &'static str {
    if id.starts_with("crash:") {
        "crashes"
    } else if id == "units" {
        "failed units"
    } else if id.starts_with("disk:") {
        "disks"
    } else {
        "journal"
    }
}

/// The area names out of the `NotRead` lines ("journal: journalctl is not installed" gives "journal").
pub fn unread_areas(not_read: &[String]) -> Vec<String> {
    not_read.iter().map(|l| l.split(':').next().unwrap_or(l).trim().to_string()).collect()
}

pub fn point(f: &Finding) -> Point {
    Point { id: f.id.clone(), text: f.text.clone(), value: f.value }
}

impl History {
    /// A missing, damaged or foreign file is an empty history.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read(path) else { return Self::empty() };
        match serde_json::from_slice::<Self>(&raw) {
            Ok(h) if h.version == VERSION => h,
            _ => {
                tracing::warn!("the weekly health history {} could not be read and is started again", path.display());
                Self::empty()
            }
        }
    }

    fn empty() -> Self {
        Self { version: VERSION, runs: Vec::new() }
    }

    /// Add a run, drop the oldest beyond `MAX_RUNS`.
    pub fn push(&mut self, run: Run) {
        self.runs.push(run);
        let extra = self.runs.len().saturating_sub(MAX_RUNS);
        self.runs.drain(..extra);
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let body = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::atomic::write(path, &body)
    }

    /// The first run of the unbroken row that ends at `end` (an index) for `id`: a run that did not read the area is skipped, one that read it and lacks the id ends the row.
    fn row_start(&self, id: &str, end: usize) -> i64 {
        let mut since = self.runs[end].time;
        for run in self.runs[..end].iter().rev() {
            if run.unread.iter().any(|a| a == area(id)) {
                continue;
            }
            if !run.findings.iter().any(|p| p.id == id) {
                break;
            }
            since = run.time;
        }
        since
    }

    /// The latest run against the one before it.
    pub fn trend(&self) -> Vec<Trend> {
        let Some(last) = self.runs.len().checked_sub(1) else { return Vec::new() };
        let latest = &self.runs[last];
        let before = last.checked_sub(1).map(|i| (i, &self.runs[i]));
        let mut out = Vec::new();
        for p in &latest.findings {
            let was = before.and_then(|(_, r)| r.findings.iter().find(|q| q.id == p.id));
            let (change, previous) = match was {
                None => (Change::New, None),
                Some(q) if p.value > q.value => (Change::Worse, Some(q.value)),
                Some(q) if p.value < q.value => (Change::Better, Some(q.value)),
                Some(q) => (Change::Same, Some(q.value)),
            };
            out.push(Trend { id: p.id.clone(), text: p.text.clone(), change, since: self.row_start(&p.id, last), previous });
        }
        if let Some((i, prev)) = before {
            for q in prev.findings.iter().filter(|q| !latest.findings.iter().any(|p| p.id == q.id) && !latest.unread.iter().any(|a| a == area(&q.id))) {
                out.push(Trend { id: q.id.clone(), text: q.text.clone(), change: Change::Gone, since: self.row_start(&q.id, i), previous: Some(q.value) });
            }
        }
        out
    }
}

fn date(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// The end of the result line: "Trend: 3 failed units: worse since 2026-11-22; ..." for the items that are not new; empty when there are none.
pub fn trend_line(trend: &[Trend]) -> Option<String> {
    let parts: Vec<String> = trend.iter().filter(|t| t.change != Change::New).take(5).map(|t| format!("{}: {} since {}", t.text, t.change.word(), date(t.since))).collect();
    if parts.is_empty() { None } else { Some(format!("Trend: {}", parts.join("; "))) }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
