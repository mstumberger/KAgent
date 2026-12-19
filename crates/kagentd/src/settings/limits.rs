//! Checks of a settings patch that live beside `settings.rs`: `silentRounds` (agent-loop.md I.1, config.md section 2) and the values of
//! `toolOverrides`.

use kagent_core::permission::ToolOverride;
use serde_json::Value;

/// The most `silentRounds` may be (config.md section 2).
pub const MAX_SILENT_ROUNDS: usize = 100;

pub(super) fn default_silent_rounds() -> usize {
    kagent_core::agent::conduct::DEFAULT_SILENT_ROUNDS
}

/// `silentRounds` is 0 (off) to `MAX_SILENT_ROUNDS`.
pub(super) fn check_silent_rounds(n: usize) -> Result<(), String> {
    if n > MAX_SILENT_ROUNDS {
        return Err(format!("invalid settings: silentRounds is 0 (off) to {MAX_SILENT_ROUNDS}"));
    }
    Ok(())
}

/// `toolOverrides` in a patch may only be `allow`, `ask` or `deny`; `null` removes the
/// tool's override (the recursive merge cannot drop a key).
pub(super) fn check_tool_overrides(patch: &Value) -> Result<(), String> {
    let Some(overrides) = patch.get("toolOverrides").and_then(Value::as_object) else { return Ok(()) };
    for (tool, value) in overrides {
        if value.is_null() {
            continue;
        }
        if ToolOverride::parse(value.as_str().unwrap_or("")).is_none() {
            return Err(format!("invalid settings: toolOverrides.{tool} must be allow, ask or deny"));
        }
    }
    Ok(())
}
