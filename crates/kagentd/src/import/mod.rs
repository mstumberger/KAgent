//! Import from other agents (import.md): the readers of Claude Code's and ZCode's sessions (M1), then the core (idempotent, streamed)
//! and the command line. A session of another tool is untrusted text and is stored as history, never as something to run.

// Until the core uses it (the next commit).
#![allow(dead_code)]

pub mod claude;
mod lines;
pub mod model;
pub mod zcode;
#[cfg(test)]
pub mod testing;
