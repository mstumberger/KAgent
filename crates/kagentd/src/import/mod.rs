//! Import from other agents (import.md): the readers of Claude Code's and ZCode's sessions (M1), the core (idempotent, streamed),
//! the command line and the routes of the guide (M2). A session of another tool is untrusted text and is stored as history, never
//! as something to run.

mod build;
pub mod claude;
pub mod cli;
pub mod copilot;
pub mod commands_http;
pub mod core;
pub mod http;
pub mod instructions;
pub mod instructions_http;
pub mod instructions_prep;
pub mod lines;
pub mod mcp;
pub mod mcp_http;
mod mcp_zcode;
pub mod model;
pub mod prose;
pub mod redact;
pub mod scan;
pub mod secret_shape;
pub mod sources;
#[cfg(test)]
mod cost_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod instructions_hook;
#[cfg(test)]
mod instructions_http_tests;
#[cfg(test)]
mod instructions_guard_tests;
#[cfg(test)]
mod instructions_tests;
#[cfg(test)]
mod prose_tests;
#[cfg(test)]
mod regression_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_big;
#[cfg(test)]
mod tests_copilot;
#[cfg(test)]
pub mod testing;
pub mod zcode;
