//! Move (models-folder.md section 8.1; security work: it moves the owner's model files, tens of gigabytes, between folders and file
//! systems). KAgent's own model files that are not under `<root>/kagent/` of the folder in use (the old layout, the previous folder,
//! speech and OCR files under `<data>`) are brought there: a plan first (`plan`), shown to the owner, started only by the owner's click
//! (`http`); each file moved by a journaled step sequence (`step`, `journal`) that never replaces a file and never removes a source before
//! its destination is proven; the records follow (`records`); a daemon killed at any point recovers every file to "not moved" or
//! "moved" (`recover`).

pub mod http;
pub mod journal;
pub mod plan;
pub mod recover;
pub mod records;
pub mod run;
pub mod step;
pub mod waiting;
mod walk;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_kill;
#[cfg(test)]
mod tests_guards;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_waiting;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

/// What a test changes.
#[derive(Default)]
pub struct Cfg {
    /// Tests only: the run stops once as if the daemon was killed right after this file state was written (nothing after it runs, the
    /// journal has no end, the lock stays).
    pub kill_after: Mutex<Option<journal::Step>>,
    /// Tests only (never set otherwise): every source counts as on another file system, and a link fails as `link(2)` does there (`EXDEV`).
    pub exdev: AtomicBool,
    /// Tests only: the OCR pins the plan reads instead of the shipped table (small files).
    pub ocr_pins: Mutex<Option<crate::ocr::pins::Pins>>,
}

/// The Moves of this daemon: their settings and the run that is active.
#[derive(Default)]
pub struct Moves {
    pub(crate) cfg: Cfg,
    pub(crate) active: Mutex<Option<Arc<run::Active>>>,
    /// What the views last read of the plan (`waiting`), and what it was read for.
    pub(crate) waiting: Mutex<Option<waiting::Cached>>,
    /// Counts the Moves that ended and the folder changes: a new count means the cached lookup is stale.
    pub(crate) generation: AtomicU64,
    /// Tests: how many times a view walked the previous folder.
    pub(crate) walks: AtomicUsize,
}
