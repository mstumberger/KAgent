//! The client of `/api/agent/*` (agent-integration.md sections 7 and 8): the `kagent` command (`src/bin/kagent.rs`) and the MCP server
//! (`kagentd mcp`) are built on it. It holds an AGENT token, from the environment or a private file, and nothing else: it has no way
//! to read the owner's token, and it refuses a token that is not an agent token. (`owner_token`, `mcp_args` and `mcp_run` are the one exception:
//! the owner's `kagent mcp` commands; `kagentd mcp` never calls them.) Included by both binaries (`#[path]`), so it is
//! self-contained: no `crate::` of the daemon.

pub mod args;
pub mod client;
pub mod exit;
pub mod mcp_args;
pub mod mcp_login;
pub mod mcp_run;
pub mod owner_token;
pub mod render;
pub mod run;
pub mod token;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_mcp;
