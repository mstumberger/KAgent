//! What a workflow worker may write, enforced when its call runs. The protected paths of the run come first (workflows.md section 31):
//! the file tools refuse one whatever the task's write-set says. Then the write-set (section 25.6, OH-3): the file tools write only
//! inside the task's `may_change`, and the shell runs only what the task's `actions` allow. A refusal is reported to the engine, which
//! records it on the task. The checks of the round (`workflow::protect_run`, `workflow::writeset_check`) are the second line.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::workflow::protect::{self, Source};
use crate::workflow::writeset::{self, Action};

/// Told of each refusal.
pub type Report = Arc<dyn Fn(&Refused) + Send + Sync>;

/// The tools that write a file a worker names.
pub const FILE_WRITES: [&str; 3] = ["write_file", "write", "edit_file"];

/// One refused call: which rule (`tool` or `protect`), the tool, the path (empty for the shell) and the sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub how: &'static str,
    pub tool: String,
    pub path: String,
    pub why: String,
}

#[derive(Clone)]
pub struct WriteGuard {
    /// The task's folder: the project, or its worktree.
    pub root: PathBuf,
    /// The task's `may_change`; `None`: the task has no write-set, and only the protected paths hold.
    pub patterns: Option<Vec<String>>,
    pub actions: Vec<Action>,
    /// The run's protected patterns, read when a call runs: one the owner just added holds from the next call.
    pub protected: Source,
    pub home: PathBuf,
    pub report: Option<Report>,
}

impl std::fmt::Debug for WriteGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteGuard").field("root", &self.root).field("patterns", &self.patterns).field("actions", &self.actions).field("protected", &(self.protected)()).finish()
    }
}

const PROPOSAL: &str = "report the change as a proposal in your answer instead";

impl WriteGuard {
    /// The refusal of a call, or `None`. `read_only`: the call's assessment.
    pub fn refusal(&self, tool: &str, input: &Value, read_only: bool) -> Option<Refused> {
        let refused = |how: &'static str, path: String, why: String| Some(Refused { how, tool: tool.to_string(), path, why });
        let file = FILE_WRITES.contains(&tool);
        let path = if file { input.get("path").or_else(|| input.get("file_path")).and_then(Value::as_str).unwrap_or_default() } else { "" };
        if file {
            // No answer from the engine is no permission: the call is refused.
            let Some(protected) = (self.protected)() else { return refused("protect", path.to_string(), "the run of this worker is gone, so its protected paths cannot be read".into()) };
            if let Some(hit) = protect::covers(&self.root, &protected, path, &self.home) {
                let why = protect::tool_refusal(&hit);
                return refused("protect", hit, why);
            }
        }
        let patterns = self.patterns.as_ref()?;
        if file {
            if !self.actions.contains(&Action::Edit) {
                return refused("tool", path.to_string(), format!("this task's actions do not include edit: {PROPOSAL}"));
            }
            let set = patterns.join(", ");
            return match writeset::relative(&self.root, path, &self.home) {
                Err(why) => refused("tool", path.to_string(), format!("{why}: it is outside this task's may_change ({set}): {PROPOSAL}")),
                Ok(rel) if writeset::reserved(&rel) => refused("tool", rel.clone(), format!("{rel} is under .git or .kagent, which no task may change: {PROPOSAL}")),
                Ok(rel) if !writeset::matches_any(patterns, &rel) => refused("tool", rel.clone(), format!("{rel} is outside this task's may_change ({set}): {PROPOSAL}")),
                Ok(_) => None,
            };
        }
        if tool == "shell" {
            let command = input.get("command").and_then(Value::as_str).unwrap_or_default();
            return writeset::shell_refusal(command, read_only, &self.actions).and_then(|why| refused("tool", String::new(), format!("{why}: {PROPOSAL}")));
        }
        None
    }
}
