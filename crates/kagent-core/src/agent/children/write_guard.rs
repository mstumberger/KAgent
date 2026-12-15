//! The write-set of a workflow worker, enforced when its call runs (workflows.md section 25.6, OH-3): the file tools write only inside
//! the task's `may_change`, and the shell runs only what the task's `actions` allow. A refusal is reported to the engine, which records
//! it on the task. The diff check of the round (`workflow::writeset_check`) is the second line.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::workflow::writeset::{self, Action};

/// Told of each refusal: the tool, the path (empty for the shell) and the sentence.
pub type Report = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

/// The tools that write a file a worker names.
pub const FILE_WRITES: [&str; 3] = ["write_file", "write", "edit_file"];

#[derive(Clone)]
pub struct WriteGuard {
    /// The task's folder: the project, or its worktree.
    pub root: PathBuf,
    pub patterns: Vec<String>,
    pub actions: Vec<Action>,
    pub home: PathBuf,
    pub report: Option<Report>,
}

impl std::fmt::Debug for WriteGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteGuard").field("root", &self.root).field("patterns", &self.patterns).field("actions", &self.actions).finish()
    }
}

const PROPOSAL: &str = "report the change as a proposal in your answer instead";

impl WriteGuard {
    /// The path and the sentence of a refused call, or `None`. `read_only`: the call's assessment.
    pub fn refusal(&self, tool: &str, input: &Value, read_only: bool) -> Option<(String, String)> {
        if FILE_WRITES.contains(&tool) {
            let path = input.get("path").or_else(|| input.get("file_path")).and_then(Value::as_str).unwrap_or_default().to_string();
            if !self.actions.contains(&Action::Edit) {
                return Some((path, format!("this task's actions do not include edit: {PROPOSAL}")));
            }
            let set = self.patterns.join(", ");
            return match writeset::relative(&self.root, &path, &self.home) {
                Err(why) => Some((path, format!("{why}: it is outside this task's may_change ({set}): {PROPOSAL}"))),
                Ok(rel) if writeset::reserved(&rel) => Some((rel.clone(), format!("{rel} is under .git or .kagent, which no task may change: {PROPOSAL}"))),
                Ok(rel) if !writeset::matches_any(&self.patterns, &rel) => Some((rel.clone(), format!("{rel} is outside this task's may_change ({set}): {PROPOSAL}"))),
                Ok(_) => None,
            };
        }
        if tool == "shell" {
            let command = input.get("command").and_then(Value::as_str).unwrap_or_default();
            return writeset::shell_refusal(command, read_only, &self.actions).map(|why| (String::new(), format!("{why}: {PROPOSAL}")));
        }
        None
    }
}
