//! A backtest as it is kept (workflows.md sections 32.3 and 32.5): `<data>/backtests/<id>.json`, 0600, written atomically.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::super::budget::Limits;
use super::super::model::PendingCheck;
use super::Variant;
use crate::audit::remote::RemoteOrigin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BacktestState {
    Running,
    /// The check commands of the next replay wait for the owner.
    AwaitingChecks,
    /// Not enough free space for the next replay: it goes on after Continue.
    WaitingDisk,
    /// The daemon restarted: nothing goes on by itself, Continue does.
    Halted,
    Done,
    Stopped,
}

impl BacktestState {
    pub fn is_open(self) -> bool {
        !matches!(self, Self::Done | Self::Stopped)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Queued,
    Running,
    /// The replay ended, whatever its outcome.
    Done,
    /// It cannot be replayed (a commit, folder, profile or model that is gone).
    Unavailable,
    /// The replay could not be started.
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Item {
    pub source: String,
    #[serde(default)]
    pub replay: Option<String>,
    pub state: ItemState,
    #[serde(default)]
    pub why: String,
    /// Worktrees of the replay that were kept, each with why.
    #[serde(default)]
    pub kept: Vec<String>,
}

/// What a waiting backtest read and what it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiskWait {
    /// `None`: the figure could not be read.
    pub free_gb: Option<u64>,
    pub need_gb: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Backtest {
    pub id: String,
    pub set: String,
    pub revision: u32,
    /// The owner deleted the set after this backtest ended; a later set of the same name is another set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_deleted: bool,
    pub variant: Variant,
    pub budget: Limits,
    pub remove_worktrees: bool,
    pub state: BacktestState,
    pub items: Vec<Item>,
    #[serde(default)]
    pub disk: Option<DiskWait>,
    #[serde(default)]
    pub pending_checks: Vec<PendingCheck>,
    #[serde(default)]
    pub reason: String,
    /// The Paired device that started it (remote.md section 10.2): every replay is its, and it stops with the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<RemoteOrigin>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// `bt_` and 8 lowercase hex digits: the only shape of an id that becomes a file name.
pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("bt_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

pub struct BacktestStore {
    dir: PathBuf,
}

impl BacktestStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn save(&self, b: &Backtest) -> std::io::Result<()> {
        if !valid_id(&b.id) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a backtest id"));
        }
        std::fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(b).map_err(std::io::Error::other)?;
        crate::atomic::write_with(&self.dir.join(format!("{}.json", b.id)), &bytes, crate::atomic::Options::PRIVATE_SYNCED)
    }

    /// Every readable record; one that cannot be read is skipped with a warning and left on disk.
    pub fn load_all(&self) -> Vec<Backtest> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out = Vec::new();
        for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Backtest>(&b).map_err(|e| e.to_string())) {
                Ok(b) if valid_id(&b.id) => out.push(b),
                Ok(_) => tracing::warn!("backtest {} has a wrong id: skipped", path.display()),
                Err(why) => tracing::warn!("backtest {} could not be read: {why}", path.display()),
            }
        }
        out
    }
}
