//! Import from other agents (import.md): the readers of Claude Code's and ZCode's sessions (M1), the core (idempotent, streamed),
//! the command line and the routes of the guide (M2). A session of another tool is untrusted text and is stored as history, never
//! as something to run.

mod build;
pub mod claude;
pub mod cli;
pub mod core;
mod lines;
pub mod model;
pub mod redact;
// Used by the routes of the guide (the commit after).
#[allow(dead_code)]
pub mod scan;
pub mod sources;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_big;
#[cfg(test)]
pub mod testing;
pub mod zcode;
