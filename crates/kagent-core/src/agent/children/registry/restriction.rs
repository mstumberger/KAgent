//! What a restricted session may do: the `Restriction` of a subagent; moved from agent/children/registry.rs.

use super::*;

/// What a session may do beyond the enabled groups: a subagent's profile.
#[derive(Debug, Clone, Default)]
pub(crate) struct Restriction {
    /// The groups its tools must be in; `None` = every enabled group.
    pub groups: Option<Vec<String>>,
    /// Every call that is not read-only is refused (`explore`).
    pub read_only: bool,
    /// A subagent: it has no tools over subagents.
    pub child: bool,
    /// A worker of a workflow run: it has `report_progress` and `ask`.
    pub worker: bool,
    /// The planner of a run: a worker with no task, so `report_progress` has nothing to record for it (it has `ask`).
    pub planner: bool,
    /// The next answer must follow this JSON schema (workflows.md section 3.2): the request declares no tools, as a provider
    /// that is held to a schema cannot also call them.
    pub answer_schema: Option<serde_json::Value>,
    /// The write-set and actions of a workflow worker's task (workflows.md section 25.6).
    pub write_guard: Option<super::write_guard::WriteGuard>,
    /// The sandbox box of a workflow worker (workflows.md section 29): its commands, its file tools, a coder's files-only box.
    pub worker_box: Option<crate::sandbox::worker::WorkerBox>,
}

impl Restriction {
    /// Why the box of a workflow worker refuses `tool` (workflows.md section 29.12): a worker of a sandboxed project has only the tools
    /// of the list, the web only with the owner's tick; a worker without its box has nothing that reads or changes the machine.
    pub(crate) fn worker_refusal(&self, tool: &str) -> Option<String> {
        use crate::sandbox::worker::Commands;
        use crate::sandbox::worker_tools::{refusal, refusal_without_box};
        if !self.worker {
            return None;
        }
        match self.worker_box.as_ref().map(|b| &b.commands) {
            None => refusal_without_box(tool),
            Some(Commands::Sandboxed { network, .. }) => refusal(tool, *network),
            Some(Commands::Unsandboxed) => None,
        }
    }

    pub(crate) fn allows(&self, tool: &str) -> bool {
        self.worker_refusal(tool).is_none()
            && !(self.child && ORCHESTRATION.contains(&tool))
            && !(self.child && MEMORY_WRITE.contains(&tool))
            && !((self.child || self.worker) && CHILD_NEVER.contains(&tool))
            && (self.worker || !WORKER_ONLY.contains(&tool))
            && !(self.planner && tool == "report_progress")
            && self.groups.as_ref().map_or(!crate::tools::is_mcp(tool) || crate::tools::is_code_graph(tool), |groups| groups.iter().any(|g| g == crate::tools::group_of(tool)))
    }
}

#[cfg(test)]
mod seccheck_tests {
    use super::Restriction;

    /// security-checks.md section 10: no subagent and no worker has the tool, whatever its groups are.
    #[test]
    fn no_subagent_and_no_worker_has_the_security_check() {
        let groups = Some(vec!["seccheck".to_string()]);
        for r in [Restriction { child: true, groups: groups.clone(), ..Default::default() }, Restriction { worker: true, groups: groups.clone(), ..Default::default() }] {
            assert!(!r.allows("security_check"), "{r:?}");
        }
        assert!(Restriction { groups, ..Default::default() }.allows("security_check"));
    }
}
