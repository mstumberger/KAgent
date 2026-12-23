//! Moving an existing Ollama install to llama.cpp (local-models.md section 13D; security work and a migration): Ollama's models on disk
//! are read as data (`store`) and made available to KAgent's router by hard link, references follow only after the router loaded each
//! file, and every step is journaled and can be undone. Only the owner's click on the page starts it.

pub mod files;
pub mod http;
pub mod plan;
pub mod preview_refs;
pub mod refs;
pub mod store;
pub mod targets;

#[cfg(test)]
pub(crate) mod fake_store;
#[cfg(test)]
mod tests_files;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_store;

use std::path::PathBuf;

/// What a test changes.
pub struct Cfg {
    /// The folders looked at for Ollama's store when the owner typed none; `None`: the usual places (section 13D.1). Under `cfg(test)`
    /// the default is an empty list, so no test ever looks at a real store.
    pub store: Option<Vec<PathBuf>>,
}

impl Default for Cfg {
    fn default() -> Self {
        Self { store: if cfg!(test) { Some(Vec::new()) } else { None } }
    }
}

/// The migrations of this daemon: their settings.
#[derive(Default)]
pub struct Migrations {
    pub(crate) cfg: Cfg,
}
