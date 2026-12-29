//! `workflow_status` with `pull_requests: true` (pr-readiness.md section 9): the stored state of a run's watched pull requests, one
//! fixed sentence each. It reads what the daemon's watches stored and never starts a program or a call to GitHub: a model's call would
//! spend the owner's GitHub budget on a stranger's prompt, and the sentence says how old its reading is. GitHub's own words (a check
//! name, a branch, an error) are not in the sentences. It is refused at execution while the owner has watching switched off.

use std::sync::Arc;

use super::workflow::WorkflowAccess;
use crate::tool::ToolOutput;

/// The daemon's stored lines of a run's watches, or why they are not given (the setting is off).
pub type ReadinessLines = Arc<dyn Fn(&str) -> Result<Vec<String>, String> + Send + Sync>;

impl WorkflowAccess {
    /// The daemon attaches the reader of its stored watches.
    pub fn set_readiness(&self, lines: ReadinessLines) {
        *self.readiness.write().unwrap() = Some(lines);
    }
}

/// The answer of `workflow_status` with `pull_requests`. `visible` gives the id of a run the session may see (the same check as
/// the plain status), `None` for one it may not: that run is as good as one that does not exist.
pub(super) fn answer(access: &WorkflowAccess, run: Option<&str>, visible: impl Fn(&str) -> Option<String>) -> ToolOutput {
    let Some(id) = run.map(str::trim).filter(|r| !r.is_empty()) else {
        return ToolOutput::not_done("pull_requests needs a run", "give run, a run id from workflow_status");
    };
    let Some(run) = visible(id) else {
        return ToolOutput::not_done(&format!("no run '{id}'"), "call workflow_status without run to list them");
    };
    let Some(read) = access.readiness.read().unwrap().clone() else {
        return ToolOutput::not_done("watching pull requests is not available", "it is not attached in this program");
    };
    match read(&run) {
        Err(why) => ToolOutput::not_done(&why, "the owner turns it on in Settings -> Workflows -> Publishing"),
        Ok(lines) if lines.is_empty() => ToolOutput::ok(format!("No pull request of run {run} is watched.")),
        Ok(lines) => ToolOutput::ok(lines.join("\n")),
    }
}
