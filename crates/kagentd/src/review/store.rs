//! The review's files (factory.md sections 9.4 to 9.7, config.md section 32): the findings with their state, the sessions reviewed,
//! the count of the day (kept over restarts) and the report of the last review. All 0600 and atomic.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::findings::{Finding, State};

/// The store keeps at most this many findings; decided ones go first.
pub const MAX_FINDINGS: usize = 500;

/// What became of one session of a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No signal, no run.
    Clean,
    /// A run read it.
    Reviewed,
    /// Findings from code only: the cap, or the run could not start or failed.
    Signals,
    /// Not read: imported, a rule, not finished, reviewed before.
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionReport {
    pub id: String,
    pub title: String,
    pub outcome: Outcome,
    pub findings: usize,
    pub dropped: usize,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    pub sessions: Vec<SessionReport>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Count {
    day: Option<NaiveDate>,
    count: u32,
}

pub struct Files {
    pub dir: PathBuf,
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
    }
    kagent_core::atomic::write_with(path, bytes, kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

impl Files {
    fn read<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        std::fs::read(self.dir.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn put<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        write(&self.dir.join(name), &serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?)
    }

    pub fn findings(&self) -> Vec<Finding> {
        self.read("findings.json")
    }

    /// Keep `all`, at most `MAX_FINDINGS`: the oldest decided ones go first, then the oldest.
    pub fn save_findings(&self, mut all: Vec<Finding>) -> Result<(), String> {
        while all.len() > MAX_FINDINGS {
            let at = all.iter().position(|f| f.state != State::Proposed).unwrap_or(0);
            all.remove(at);
        }
        self.put("findings.json", &all)
    }

    pub fn reviewed(&self) -> BTreeMap<String, DateTime<Utc>> {
        self.read("reviewed.json")
    }

    pub fn mark_reviewed(&self, session: &str) -> Result<(), String> {
        let mut all = self.reviewed();
        all.insert(session.to_string(), Utc::now());
        // The oldest go when the list is long: a session that old is not "today's" any more.
        while all.len() > 5_000 {
            let Some(oldest) = all.iter().min_by_key(|(_, t)| **t).map(|(k, _)| k.clone()) else { break };
            all.remove(&oldest);
        }
        self.put("reviewed.json", &all)
    }

    /// Sessions sent to Claude Code on `today`.
    pub fn count(&self, today: NaiveDate) -> u32 {
        let c: Count = self.read("count.json");
        if c.day == Some(today) { c.count } else { 0 }
    }

    pub fn add_count(&self, today: NaiveDate) -> Result<(), String> {
        let n = self.count(today) + 1;
        self.put("count.json", &Count { day: Some(today), count: n })
    }

    pub fn last(&self) -> Option<Report> {
        std::fs::read(self.dir.join("last.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn save_last(&self, report: &Report) -> Result<(), String> {
        self.put("last.json", report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_is_of_today_and_survives_a_new_reader_and_reviewed_sessions_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let f = Files { dir: dir.path().to_path_buf() };
        let day = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        f.add_count(day).unwrap();
        f.add_count(day).unwrap();
        assert_eq!(Files { dir: dir.path().to_path_buf() }.count(day), 2);
        assert_eq!(f.count(day.succ_opt().unwrap()), 0);
        f.mark_reviewed("s1").unwrap();
        assert!(Files { dir: dir.path().to_path_buf() }.reviewed().contains_key("s1"));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.path().join("count.json")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
