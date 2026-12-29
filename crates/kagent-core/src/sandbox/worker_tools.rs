//! The tools of a workflow worker whose project is sandboxed (workflows.md section 29.12, security work): only the tools on this list,
//! the web only with the owner's network tick. Every other tool, a new one included, is hidden from the model and refused when it is
//! called. A worker session without its box (it should never happen) keeps only the tools that touch nothing of the machine.

/// When a listed tool is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Always: it works only in the task's folder, or on the worker's own run and notes.
    Always,
    /// Only with the owner's network tick for the project's workers: it sends a request out.
    WithNetwork,
}

/// The list: (tool, when, why).
pub const LISTED: [(&str, Use, &str); 17] = [
    ("read_file", Use::Always, "reads only what the deny list does not hide, checked on what was opened"),
    ("list_dir", Use::Always, "the same rule as read_file"),
    ("search_files", Use::Always, "the same rule; a folder that holds the deny list is refused"),
    ("write_file", Use::Always, "writes only in the task's folder (section 29.6)"),
    ("write", Use::Always, "writes only in the task's folder"),
    ("edit_file", Use::Always, "writes only in the task's folder"),
    ("shell", Use::Always, "runs in the sandbox (section 29.4)"),
    ("report_progress", Use::Always, "its own task's progress"),
    ("ask", Use::Always, "a question to the owner through its run"),
    ("todo_write", Use::Always, "its own notes"),
    ("todo_read", Use::Always, "its own notes"),
    ("memory_search", Use::Always, "reads the owner's memory (a subagent never writes it)"),
    ("memory_get", Use::Always, "reads the owner's memory"),
    ("tool_search", Use::Always, "finds only the tools of this list"),
    ("load_skill", Use::Always, "reads a skill's instructions"),
    ("web_fetch", Use::WithNetwork, "sends a request out: only with the owner's network tick"),
    ("web_search", Use::WithNetwork, "sends a request out: only with the owner's network tick"),
];

/// The tools a worker session without its box keeps: nothing that reads or changes the machine.
const WITHOUT_BOX: [&str; 5] = ["report_progress", "ask", "todo_write", "todo_read", "tool_search"];

/// Whether a worker of a sandboxed project (network: the owner's tick) may call `tool`.
pub fn allowed(tool: &str, network: bool) -> bool {
    LISTED.iter().any(|(name, when, _)| *name == tool && (*when == Use::Always || network))
}

/// Why a worker of a sandboxed project may not call `tool`, or `None`.
pub fn refusal(tool: &str, network: bool) -> Option<String> {
    if allowed(tool, network) {
        return None;
    }
    if LISTED.iter().any(|(name, _, _)| *name == tool) {
        return Some(format!("not executed: {tool} sends a request out, and the owner did not give this project's workers the network (Settings -> Workflows -> Sandbox)"));
    }
    Some(format!("not executed: {tool} is not on the list of a worker of a sandboxed project (workflows.md section 29.12): use the files, the shell, your notes and the run"))
}

/// What a worker session whose box is not set (`None`) may call: `None` when allowed, else why not.
pub fn refusal_without_box(tool: &str) -> Option<String> {
    (!WITHOUT_BOX.contains(&tool)).then(|| format!("not executed: this worker has no sandbox box (workflows.md section 29.2), so {tool} is refused: nothing of the machine is read or changed without it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_needs_the_tick_and_anything_unlisted_is_refused() {
        assert!(allowed("shell", false) && allowed("read_file", false));
        assert!(!allowed("web_fetch", false) && allowed("web_fetch", true));
        for t in ["process_list", "journal", "settings", "terminal", "input", "undo_change", "tasks", "skill_save", "agent_run", "coder_run", "mcp__x__y", "mcp__code-graph__q", "a_tool_of_tomorrow"] {
            assert!(!allowed(t, true), "{t}");
            assert!(refusal(t, true).unwrap().contains("not on the list"), "{t}");
        }
        assert!(refusal("web_fetch", false).unwrap().contains("network"));
        assert!(refusal_without_box("shell").unwrap().contains("no sandbox box"));
        assert!(refusal_without_box("write_file").is_some() && refusal_without_box("read_file").is_some());
        assert!(refusal_without_box("report_progress").is_none());
    }
}
