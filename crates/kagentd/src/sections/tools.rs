//! settings.tools (config.md section 11.20): which tools a chat model is shown. `declare` is `all` (every enabled tool, as
//! before) or `core` (a small core set and `tool_search`; agent-loop.md section D).

use kagent_core::agent::declare::Declare;
use serde::{Deserialize, Serialize};

/// settings.tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolsSection {
    pub declare: Declare,
}
