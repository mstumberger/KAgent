//! Moving an existing Ollama install to llama.cpp (local-models.md section 13D; security work and a migration): Ollama's models on disk
//! are read as data (`store`) and made available to KAgent's router by hard link, references follow only after the router loaded each
//! file, and every step is journaled and can be undone. Only the owner's click on the page starts it.

pub mod apply;
pub mod apply_files;
pub mod apply_refs;
pub mod apply_router;
pub mod files;
pub mod http;
pub mod journal;
pub mod plan;
pub mod preview_refs;
pub mod refs;
pub mod recover;
pub mod rewrite;
pub mod run;
pub mod settle;
pub mod store;
pub mod targets;
pub mod undo;
pub mod undo_files;
pub mod undo_work;

#[cfg(test)]
pub(crate) mod fake_store;
#[cfg(test)]
mod tests_apply;
#[cfg(test)]
mod tests_files;
#[cfg(test)]
mod tests_journal;
#[cfg(test)]
mod tests_lock;
#[cfg(test)]
mod tests_places;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_store;
#[cfg(test)]
mod tests_undo;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What a test changes.
pub struct Cfg {
    /// The folders looked at for Ollama's store when the owner typed none; `None`: the usual places (section 13D.1). Under `cfg(test)`
    /// the default is an empty list, so no test ever looks at a real store.
    pub store: Option<Vec<PathBuf>>,
    /// How often a loading model's status is asked (2 s).
    pub poll: Duration,
    /// How long a model may take to load (180 s).
    pub load_wait: Duration,
    /// The link the files step makes (`link(2)`); a test puts in one that fails as another file system would.
    pub link: fn(&Path, &Path) -> std::io::Result<()>,
    /// Tests only: the run stops once as if the daemon was killed right after this step (no `end` line, the lock stays).
    pub kill_after: Mutex<Option<&'static str>>,
    /// Tests only: runs once between the settings snapshot of a step and its write (a change the owner makes in that window).
    #[cfg(test)]
    pub between: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Cfg {
    /// Tests only: the owner's change that lands between the snapshot and the write.
    #[cfg(test)]
    pub(crate) fn run_between(&self) {
        if let Some(f) = self.between.lock().unwrap().take() {
            f();
        }
    }
}

impl Default for Cfg {
    fn default() -> Self {
        Self { store: if cfg!(test) { Some(Vec::new()) } else { None }, poll: Duration::from_secs(2), load_wait: Duration::from_secs(180), link: files::hard_link, kill_after: Mutex::new(None), #[cfg(test)] between: Mutex::new(None) }
    }
}

/// The migrations of this daemon: their settings and the run that is active.
#[derive(Default)]
pub struct Migrations {
    pub(crate) cfg: Cfg,
    pub(crate) active: Mutex<Option<Arc<run::Active>>>,
}
