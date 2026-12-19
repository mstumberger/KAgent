//! Growth limits (docs/specs/footprint.md section 7.2): everything KAgent writes without end has a cap and a rule for what goes first.
//! `sweep` is pure over a data folder and a clock. It trims only caches, derived data, working files and rotated logs, and only
//! inside the data folder (`safe::Root`). Conversations, memories, artifacts, journals, the audit log and the owner's databases are
//! never entered for removal.

pub mod safe;
mod stores;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_never;

use std::path::Path;

use serde::{Deserialize, Serialize};

use safe::Root;

pub const MB: u64 = 1024 * 1024;
/// Total caps that are not settings (the table of section 7.2).
pub const SCREENSHOTS_MAX: u64 = 500 * MB;
pub const TASK_OUT_MAX: u64 = 100 * MB;
/// A write-ahead log over this is folded into its database by the daemon.
pub const WAL_MAX: u64 = 16 * MB;
/// An image of a session is trimmed only from this size up.
pub const IMAGE_MIN: u64 = 64 * 1024;

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86_400;

/// What the sweep keeps to; the days are 0 for "never by age".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caps {
    pub screenshot_days: u32,
    pub image_days: u32,
    pub task_out_days: u32,
    pub logs_max_mb: u32,
    pub cache_max_mb: u32,
    /// The llama.cpp router's disk prompt cache, `prompt-cache/` (local-models.md section 13.4).
    pub prompt_cache_max_mb: u32,
}

impl Default for Caps {
    fn default() -> Self {
        Self { screenshot_days: 7, image_days: 90, task_out_days: 14, logs_max_mb: 50, cache_max_mb: 200, prompt_cache_max_mb: 4096 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct Trimmed {
    pub store: String,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub store: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreInfo {
    pub id: &'static str,
    pub path: String,
    pub bytes: u64,
    /// The cap in bytes; none for a store that is never trimmed or is rotated.
    pub cap: Option<u64>,
    pub over: bool,
    /// What goes first, and what never does (the words of the table).
    pub trims: &'static str,
    pub never: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct Report {
    /// Unix seconds of the sweep.
    pub at: i64,
    pub trimmed: Vec<Trimmed>,
    pub skipped: Vec<Skipped>,
    pub errors: Vec<Skipped>,
    pub stores: Vec<StoreInfo>,
}

impl Report {
    pub fn total_bytes(&self) -> u64 {
        self.trimmed.iter().map(|t| t.bytes).sum()
    }

    /// One line for the log and the page.
    pub fn line(&self) -> String {
        if self.trimmed.is_empty() {
            return "nothing to trim".into();
        }
        self.trimmed.iter().map(|t| format!("{}: {} file(s), {} KB", t.store, t.files, t.bytes / 1024)).collect::<Vec<_>>().join("; ")
    }
}

/// The write-ahead logs of the databases in the data folder (the daemon folds the big ones into their databases).
pub fn wal_files(data: &Path) -> Vec<(std::path::PathBuf, u64)> {
    let Ok(root) = Root::new(data) else { return Vec::new() };
    let mut v: Vec<_> = root.files(root.path(), 0).into_iter().filter(|e| e.path.to_str().is_some_and(|p| p.ends_with(".sqlite-wal"))).map(|e| (e.path, e.len)).collect();
    v.sort();
    v
}

/// The sizes of the stores against their caps, nothing removed.
pub fn measure(data: &Path, caps: &Caps) -> Vec<StoreInfo> {
    match Root::new(data) {
        Ok(root) => stores::measure(&root, caps),
        Err(_) => Vec::new(),
    }
}

/// One sweep at `now` (unix seconds). Never panics and never stops at an error: a store that fails is an error line.
pub fn sweep(data: &Path, caps: &Caps, now: i64) -> Report {
    let mut report = Report { at: now, ..Default::default() };
    let root = match Root::new(data) {
        Ok(r) => r,
        Err(e) => {
            report.errors.push(Skipped { store: "data".into(), why: format!("the data folder cannot be read: {e}") });
            return report;
        }
    };
    stores::trim_all(&root, caps, now, &mut report);
    report.stores = stores::measure(&root, caps);
    report
}
