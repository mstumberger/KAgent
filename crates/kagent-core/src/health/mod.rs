//! Health check and cleanup (docs/specs/health.md): find (read-only collectors and pure parsers),
//! explain (findings grouped by cause), act (fixes that need no root, after approval, each with a
//! backup and a journal entry). Nothing here runs root.

pub mod collect;
pub mod guard;
pub mod model;
pub mod parse;
pub mod procfs;
pub mod rootcmds;
pub mod session;
pub mod walk;

#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;

pub use model::*;
