//! The profiles that come with KAgent (coders.md section 3): `<tool>-plan` and `<tool>-edit` for each tool. There is no
//! shipped profile that skips a tool's own permission checks; one exists only as a file the owner made and marked on the screen
//! (S36).

use kagent_core::agent::children::{CoderMode, CoderProfile, CoderTool};

pub fn builtin(tools: &[CoderTool]) -> Vec<CoderProfile> {
    let mut out = Vec::new();
    for tool in tools.iter().copied() {
        for mode in [CoderMode::Plan, CoderMode::Edit] {
            let what = match mode {
                CoderMode::Plan => "reads the project and answers; changes nothing",
                CoderMode::Edit => "edits files in the project folder and runs its tests and builds",
            };
            out.push(CoderProfile { name: format!("{}-{}", tool.id(), mode.id()), description: format!("{}: {what}.", tool.label()), tool, mode, model: String::new(), skip_permissions: false });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_has_a_plan_and_an_edit_profile_and_none_skips_the_checks() {
        let all = builtin(&CoderTool::ALL);
        let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["claude-plan", "claude-edit", "agy-plan", "agy-edit", "opencode-plan", "opencode-edit"]);
        assert!(all.iter().all(|p| !p.skip_permissions && p.model.is_empty()));
        assert!(!names.iter().any(|n| n.starts_with("codex")), "Codex comes with S36");
    }
}
