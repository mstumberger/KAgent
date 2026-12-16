//! The tools of a workflow worker (workflows.md section 29.2, security work): a worker session without its box (it should never
//! happen) keeps only the tools that touch nothing of the machine; every other tool is hidden from the model and refused when called.

/// The tools a worker session without its box keeps: nothing that reads or changes the machine.
const WITHOUT_BOX: [&str; 5] = ["report_progress", "ask", "todo_write", "todo_read", "tool_search"];

/// What a worker session whose box is not set (`None`) may call: `None` when allowed, else why not.
pub fn refusal_without_box(tool: &str) -> Option<String> {
    (!WITHOUT_BOX.contains(&tool)).then(|| format!("not executed: this worker has no sandbox box (workflows.md section 29.2), so {tool} is refused: nothing of the machine is read or changed without it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_without_its_box_keeps_only_its_run_and_notes() {
        assert!(refusal_without_box("shell").unwrap().contains("no sandbox box"));
        assert!(refusal_without_box("write_file").is_some() && refusal_without_box("read_file").is_some());
        assert!(refusal_without_box("report_progress").is_none());
    }
}
