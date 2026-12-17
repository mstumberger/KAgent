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
                _ => "edits files in the project folder and runs its tests and builds",
            };
            out.push(CoderProfile { name: format!("{}-{}", tool.id(), mode.id()), description: format!("{}: {what}.", tool.label()), tool, mode, model: String::new(), skip_permissions: false });
        }
        // Machine research (coders.md section 14): Claude Code only, after its plan and edit profiles.
        if tool == CoderTool::Claude {
            let description = "Claude Code: reads this machine through KAgent's read-only tools and answers; changes nothing, has no project. What it reads goes to Anthropic.".to_string();
            out.push(CoderProfile { name: super::research::PROFILE.into(), description, tool, mode: CoderMode::Research, model: String::new(), skip_permissions: false });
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
        assert_eq!(names, ["claude-plan", "claude-edit", "claude-research", "agy-plan", "agy-edit", "opencode-plan", "opencode-edit", "codex-plan", "codex-edit"]);
        assert_eq!(all.iter().filter(|p| p.mode == CoderMode::Research).map(|p| p.tool).collect::<Vec<_>>(), [CoderTool::Claude], "only Claude Code researches the machine");
        assert!(all.iter().all(|p| !p.skip_permissions && p.model.is_empty()));
    }
}
