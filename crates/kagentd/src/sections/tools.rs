//! settings.tools (config.md section 11.20): which tools a chat model is shown. `declare` is `all` (every enabled tool, as
//! before) or `core` (the default) (a small core set and `tool_search`; agent-loop.md section D).

use kagent_core::agent::declare::Declare;
use serde::{Deserialize, Serialize};

/// settings.tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolsSection {
    pub declare: Declare,
}

/// `core` by default: with the local model it was no worse and sent a quarter fewer prompt tokens (agent-loop.md D.6).
impl Default for ToolsSection {
    fn default() -> Self {
        Self { declare: Declare::Core }
    }
}
