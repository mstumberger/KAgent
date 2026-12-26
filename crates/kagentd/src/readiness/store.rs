//! The watches and the file that keeps them (pr-readiness.md sections 3 and 4): `<data>/readiness/watches.json`, written atomically with
//! private mode. A file that cannot be read is kept aside as `watches.json.bad`, never deleted. A stored repository and number go through
//! their checks when they are read (`values.rs`), so a hand-edited file cannot carry free text into a `gh` argument.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use kagent_core::atomic::{write_with, Options};
use serde::{Deserialize, Serialize};

use super::gh::{PrNumber, Repo};
use super::verdict::Status;

pub const SCHEMA: u32 = 1;
/// Active watches at most (watching or paused).
pub const MAX_WATCHES: usize = 10;

/// The fixed codes of the watch's states, for the page, the audit and the notices.
pub mod code {
    pub const MERGED: &str = "merged";
    pub const CLOSED: &str = "closed";
    pub const TIME_LIMIT: &str = "timeLimit";
    pub const STOPPED: &str = "stopped";
    pub const NOT_KAGENTS: &str = "notKagents";
    pub const NOT_FOUND: &str = "notFound";
    pub const OFF: &str = "off";
    pub const GH_MISSING: &str = "ghMissing";
    pub const NOT_LOGGED_IN: &str = "notLoggedIn";
    pub const RATE_LIMITED: &str = "rateLimited";
    pub const ERRORS: &str = "errors";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum WatchState {
    Watching,
    /// Kept, and goes on by itself when `until` has passed (or, without it, when its cause is gone or the owner presses Check now).
    Paused { code: String, until: Option<DateTime<Utc>> },
    Ended { code: String },
}

impl WatchState {
    pub fn active(&self) -> bool {
        !matches!(self, WatchState::Ended { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    /// `<run>/<task>`.
    pub id: String,
    pub run: String,
    pub task: String,
    /// The run's title, cut: the page's words.
    pub run_title: String,
    pub repo: Repo,
    pub number: PrNumber,
    /// KAgent's own pushed branch (it passed `plain_branch`).
    pub branch: String,
    /// The sha KAgent pushed, for the `headMoved` note.
    pub pushed: Option<String>,
    pub started: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub state: WatchState,
    pub status: Option<Status>,
    /// `computing` readings in a row.
    pub unknown_reads: u32,
    /// Failed readings in a row.
    pub errors: u32,
    pub not_found_reads: u32,
    pub next_at: DateTime<Utc>,
    pub checked_at: Option<DateTime<Utc>>,
    /// The status key a notice was last sent for (a restart does not repeat it).
    pub notified: Option<String>,
    /// `gh`'s last complaint, redacted, cleaned and cut: for the owner's page only.
    pub last_error: String,
    /// The pull request's base branch as GitHub names it, cleaned and cut: for the owner's page only.
    #[serde(default)]
    pub base: String,
}

impl Watch {
    /// The link KAgent builds from validated parts.
    pub fn link(&self) -> String {
        format!("https://github.com/{}/pull/{}", self.repo.shown(), self.number)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreFile {
    pub schema_version: u32,
    pub watches: Vec<Watch>,
    /// The pause cause the owner was told about (cleared when it works again): once per cause.
    #[serde(default)]
    pub pause_notified: Option<String>,
    /// The times of the `gh` calls of the last hour (at most 120): the cap holds across a restart.
    #[serde(default)]
    pub call_times: Vec<DateTime<Utc>>,
}

impl Default for StoreFile {
    fn default() -> Self {
        StoreFile { schema_version: SCHEMA, watches: Vec::new(), pause_notified: None, call_times: Vec::new() }
    }
}

pub struct Store {
    path: PathBuf,
    /// A failed save was logged; the next ones are not, until a save works again.
    warned: std::sync::atomic::AtomicBool,
}

impl Store {
    pub fn new(dir: &Path) -> Store {
        Store { path: dir.join("watches.json"), warned: std::sync::atomic::AtomicBool::new(false) }
    }

    /// What is stored; a missing file is empty, an unreadable one is moved to `watches.json.bad` (or `.bad.N`, never over an older one).
    pub fn load(&self) -> StoreFile {
        let Ok(text) = std::fs::read_to_string(&self.path) else { return StoreFile::default() };
        match serde_json::from_str::<StoreFile>(&text) {
            Ok(f) if f.schema_version == SCHEMA => f,
            _ => {
                let mut bad = self.path.with_extension("json.bad");
                let mut n = 1;
                while bad.exists() {
                    bad = self.path.with_extension(format!("json.bad.{n}"));
                    n += 1;
                }
                tracing::warn!("the pull request watches could not be read; kept aside as {}", bad.display());
                let _ = std::fs::rename(&self.path, &bad);
                StoreFile::default()
            }
        }
    }

    pub fn save(&self, file: &StoreFile) {
        let Ok(bytes) = serde_json::to_vec_pretty(file) else { return };
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        use std::sync::atomic::Ordering;
        match write_with(&self.path, &bytes, Options::PRIVATE_SYNCED) {
            Err(e) if !self.warned.swap(true, Ordering::Relaxed) => tracing::warn!("the pull request watches could not be saved: {e}"),
            Err(_) => {}
            Ok(()) => self.warned.store(false, Ordering::Relaxed),
        }
    }
}
