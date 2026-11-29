//! The client of `/api/agent/*` (agent-integration.md sections 7 and 8): the `kagent` command (`src/bin/kagent.rs`) and the MCP server
//! (`kagentd mcp`) are built on it. It holds an AGENT token, from the environment or a private file, and nothing else: it has no way
//! to read the owner's token, and it refuses a token that is not an agent token. Included by both binaries (`#[path]`), so it is
//! self-contained: no `crate::` of the daemon.

pub mod args;
pub mod client;
pub mod exit;
pub mod render;
pub mod run;
pub mod token;

#[cfg(test)]
mod tests;
