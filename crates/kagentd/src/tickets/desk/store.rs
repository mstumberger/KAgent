//! The desk's files (factory.md section 5.4, config.md section 31): one state per ticket, the plans of its rounds, and the count of
//! the day's plan runs, kept over restarts.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// No run: `reason` says why (machine, a rule, the switch, the cap).
    Waiting,
    Planning,
    Planned,
    /// The last plan run failed, stopped or hit a limit: `reason`.
    Failed,
    Building,
    /// The build's run ended (done, failed or stopped): `reason` says how; a plan can start again (factory.md section 5.4).
    Built,
    Dropped,
}

impl Phase {
    pub fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Planning => "planning",
            Self::Planned => "planned",
            Self::Failed => "failed",
            Self::Building => "building",
            Self::Built => "built",
            Self::Dropped => "dropped",
        }
    }
}

/// The desk's state of one ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub key: String,
    pub phase: Phase,
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub plan_run: Option<String>,
    #[serde(default)]
    pub plan_session: Option<String>,
    #[serde(default)]
    pub plan_file: Option<String>,
    #[serde(default)]
    pub plan_hash: Option<String>,
    /// The model the last plan run asked for and the one it reported (coders.md section 3.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_model_asked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_model_used: Option<String>,
    #[serde(default)]
    pub brief_hash: Option<String>,
    #[serde(default)]
    pub security: bool,
    #[serde(default)]
    pub security_paths: Vec<String>,
    #[serde(default)]
    pub build_run: Option<String>,
    #[serde(default)]
    pub reason: String,
    /// The round was started by the self queue (factory.md section 10.2): its end makes no outcome of its own, the queue makes one.
    #[serde(default)]
    pub batch: bool,
    /// Who builds this ticket, as the owner chose on it (factory.md section 10.6); none: `desk.build`.
    #[serde(default)]
    pub build: Option<super::settings::Build>,
    /// What the check after a self build found (factory.md section 10.8).
    #[serde(default)]
    pub after_build: Option<AfterBuild>,
    pub updated_at: DateTime<Utc>,
}

/// The second check of a self build, on its real diff and the owner's repository (factory.md section 10.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AfterBuild {
    pub run: String,
    /// Safety files in the diff.
    #[serde(default)]
    pub paths: Vec<String>,
    /// What changed of the owner's branches and checkout.
    #[serde(default)]
    pub outside: Vec<String>,
    /// The plan named the safety files too.
    #[serde(default)]
    pub plan_named: bool,
    pub at: DateTime<Utc>,
}

impl Entry {
    pub fn new(key: &str) -> Self {
        Self { key: key.into(), phase: Phase::Waiting, round: 0, plan_run: None, plan_session: None, plan_file: None, plan_hash: None, plan_model_asked: None, plan_model_used: None, brief_hash: None, security: false, security_paths: Vec::new(), build_run: None, reason: String::new(), batch: false, build: None, after_build: None, updated_at: Utc::now() }
    }
}

/// A ticket key as a file name: `PREFIX-N`, nothing else (a key from a request never makes a path of its own).
pub fn valid_key(key: &str) -> bool {
    let Some((prefix, number)) = key.split_once('-') else { return false };
    (1..=12).contains(&prefix.len())
        && prefix.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && (1..=9).contains(&number.len())
        && number.chars().all(|c| c.is_ascii_digit())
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
    fn entry_path(&self, key: &str) -> Option<PathBuf> {
        valid_key(key).then(|| self.dir.join(format!("{key}.json")))
    }

    pub fn load(&self, key: &str) -> Option<Entry> {
        let path = self.entry_path(key)?;
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    pub fn save(&self, entry: &Entry) -> Result<(), String> {
        let path = self.entry_path(&entry.key).ok_or_else(|| format!("'{}' is not a ticket key", entry.key))?;
        write(&path, &serde_json::to_vec_pretty(entry).map_err(|e| e.to_string())?)
    }

    /// Every state on disk (a file that cannot be read is skipped and left there).
    pub fn all(&self) -> Vec<Entry> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<Entry> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json") && p.file_stem().is_some_and(|s| valid_key(&s.to_string_lossy())))
            .filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok())
            .collect();
        out.sort_by(|a: &Entry, b| a.key.cmp(&b.key));
        out
    }

    /// Write the plan of a round; the path.
    pub fn save_plan(&self, key: &str, round: u32, text: &str) -> Result<PathBuf, String> {
        self.save_round(key, "plan", round, text)
    }

    /// Write the plan (`plan`) or the research report (`research`) of a round; the path.
    pub fn save_round(&self, key: &str, what: &str, round: u32, text: &str) -> Result<PathBuf, String> {
        if !valid_key(key) {
            return Err(format!("'{key}' is not a ticket key"));
        }
        let path = self.dir.join(key).join(format!("{what}-{round}.md"));
        write(&path, text.as_bytes())?;
        Ok(path)
    }

    pub fn read_plan(&self, entry: &Entry) -> Option<String> {
        let file = entry.plan_file.as_deref()?;
        // Only a file of this desk's own folder is read.
        let path = Path::new(file);
        if !path.starts_with(&self.dir) {
            return None;
        }
        std::fs::read_to_string(path).ok()
    }

    /// The last Claude Code limit seen (`limit.rs`).
    pub fn limit(&self) -> Option<super::limit::Limit> {
        serde_json::from_slice(&std::fs::read(self.dir.join("limit.json")).ok()?).ok()
    }

    /// Where the self queue kept it before; read only while there is no `limit.json` of the desk.
    pub fn old_limit(&self) -> Option<super::limit::Limit> {
        let own = self.dir.join("limit.json");
        let old = self.dir.parent()?.join("self/limit.json");
        (!own.exists()).then(|| std::fs::read(old).ok())?.and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn save_limit(&self, l: &super::limit::Limit) -> Result<(), String> {
        write(&self.dir.join("limit.json"), &serde_json::to_vec_pretty(l).map_err(|e| e.to_string())?)
    }

    /// The plan runs started on `today`.
    pub fn count(&self, today: NaiveDate) -> u32 {
        let c: Count = std::fs::read(self.dir.join("count.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if c.day == Some(today) { c.count } else { 0 }
    }

    pub fn add_count(&self, today: NaiveDate) -> Result<(), String> {
        let n = self.count(today) + 1;
        write(&self.dir.join("count.json"), &serde_json::to_vec(&Count { day: Some(today), count: n }).map_err(|e| e.to_string())?)
    }
}

/// The local date now.
pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_a_file_name_only_in_its_one_shape() {
        for ok in ["KA-14", "IN-1", "KA2-7"] {
            assert!(valid_key(ok), "{ok}");
        }
        for bad in ["", "KA", "../KA-1", "KA-1/..", "ka-1", "KA-", "-1", "KA-1-2", "KA-1x", "KA 1"] {
            assert!(!valid_key(bad), "{bad}");
        }
    }

    #[test]
    fn a_state_written_before_the_models_loads() {
        let old = r#"{"key":"KA-1","phase":"planned","round":1,"planRun":"x","updatedAt":"2026-12-01T10:00:00Z"}"#;
        let e: Entry = serde_json::from_str(old).unwrap();
        assert_eq!((e.plan_model_asked, e.plan_model_used), (None, None));
    }

    #[test]
    fn the_count_is_of_today_and_survives_a_new_reader() {
        let dir = tempfile::tempdir().unwrap();
        let f = Files { dir: dir.path().to_path_buf() };
        let day = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        assert_eq!(f.count(day), 0);
        f.add_count(day).unwrap();
        f.add_count(day).unwrap();
        assert_eq!(Files { dir: dir.path().to_path_buf() }.count(day), 2, "read back by a new reader, as after a restart");
        assert_eq!(f.count(day.succ_opt().unwrap()), 0, "a new day counts from 0");
        assert!(f.all().is_empty(), "the count is not a ticket's state");
    }
}
