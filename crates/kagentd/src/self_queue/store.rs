//! The self queue's files (factory.md section 10, config.md section 33), all 0600 and atomic: the weekend that ran, the day's count of self
//! builds, the last Claude Code limit seen, the build runs checked after their end, and the owner's snapshot per ticket.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    /// The Saturday of the weekend that ran: written before any work, so a weekend runs once.
    pub last_weekend: Option<NaiveDate>,
    pub last_result: String,
    pub last_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Count {
    day: Option<NaiveDate>,
    count: u32,
}

/// The last Claude Code limit seen: the queue holds until `until`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub until: DateTime<Utc>,
    pub said: String,
}

/// The owner's repository when a self build started (factory.md section 10.7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Guard {
    pub project: String,
    /// `refs/heads/<name>` -> sha, but `self/*` and `kagent/*`.
    pub refs: BTreeMap<String, String>,
    /// The branch (or `HEAD`) and the sha of the checkout.
    pub head: String,
    pub status: String,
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

    pub fn state(&self) -> State {
        self.read("state.json")
    }

    pub fn save_state(&self, s: &State) -> Result<(), String> {
        self.put("state.json", s)
    }

    /// Self builds started on `today`.
    pub fn builds(&self, today: NaiveDate) -> u32 {
        let c: Count = self.read("builds.json");
        if c.day == Some(today) { c.count } else { 0 }
    }

    pub fn add_build(&self, today: NaiveDate) -> Result<(), String> {
        let n = self.builds(today) + 1;
        self.put("builds.json", &Count { day: Some(today), count: n })
    }

    pub fn limit(&self) -> Option<Limit> {
        std::fs::read(self.dir.join("limit.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn save_limit(&self, l: &Limit) -> Result<(), String> {
        self.put("limit.json", l)
    }

    pub fn checked(&self) -> Vec<String> {
        self.read("checked.json")
    }

    /// Note a build run as checked; false when it was already (the check runs once per run).
    pub fn mark_checked(&self, run: &str) -> Result<bool, String> {
        let mut all = self.checked();
        if all.iter().any(|r| r == run) {
            return Ok(false);
        }
        all.push(run.to_string());
        let over = all.len().saturating_sub(500);
        all.drain(..over);
        self.put("checked.json", &all).map(|_| true)
    }

    fn guard_path(&self, key: &str) -> Option<PathBuf> {
        crate::tickets::desk::store::valid_key(key).then(|| self.dir.join("guard").join(format!("{key}.json")))
    }

    pub fn guard(&self, key: &str) -> Option<Guard> {
        std::fs::read(self.guard_path(key)?).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn save_guard(&self, key: &str, g: &Guard) -> Result<(), String> {
        let path = self.guard_path(key).ok_or_else(|| format!("'{key}' is not a ticket key"))?;
        write(&path, &serde_json::to_vec_pretty(g).map_err(|e| e.to_string())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counts_and_marks_survive_a_new_reader_and_a_key_never_makes_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let f = Files { dir: dir.path().to_path_buf() };
        let day = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        f.add_build(day).unwrap();
        f.add_build(day).unwrap();
        let again = Files { dir: dir.path().to_path_buf() };
        assert_eq!((again.builds(day), again.builds(day.succ_opt().unwrap())), (2, 0));
        assert!(f.mark_checked("run_1").unwrap() && !again.mark_checked("run_1").unwrap());
        assert!(f.save_guard("../x", &Guard::default()).is_err());
        f.save_guard("KA-1", &Guard { head: "main".into(), ..Default::default() }).unwrap();
        assert_eq!(again.guard("KA-1").unwrap().head, "main");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.path().join("builds.json")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
