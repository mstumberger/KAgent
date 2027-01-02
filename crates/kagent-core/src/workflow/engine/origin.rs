//! From a run to what started it, a conversation or a trigger, and back: the policy of unattended work follows these links (agents.md section
//! 2c, triggers.md section 2, rule 7).

use super::*;

impl Engine {
    /// The conversation that started the run whose session is `run_session`; `None` for another session and for a run nobody's
    /// conversation started.
    pub fn origin_of(&self, run_session: &str) -> Option<String> {
        self.look(|run| (run.run_session == run_session).then(|| run.origin_session.clone()).flatten()).pop()
    }

    /// The trigger that started the run whose session is `run_session`; `None` for another session and for a run no trigger started. Not
    /// for a graph flow's: its cards hold the node (flows.md section 2.7).
    pub fn trigger_of(&self, run_session: &str) -> Option<String> {
        self.look(|run| (run.run_session == run_session && run.flow.is_none()).then(|| run.trigger.as_ref().map(|t| t.id.clone())).flatten()).pop()
    }

    /// How deep `run` stands in a chain of triggers (triggers.md section 5): its own trigger's depth, or that of the flow's run that started it.
    /// A run whose starter is gone counts as the end of a chain: nobody can say how long it was.
    pub fn trigger_depth(&self, run: &Run) -> u32 {
        let mut at = run.clone();
        // A flow starts runs of workflows, and those start none: one step, and no more than a few whatever a file says.
        for _ in 0..4 {
            match (&at.trigger, &at.parent_run) {
                (Some(t), _) => return t.depth,
                (None, None) => return 0,
                (None, Some(parent)) => match self.get(parent) {
                    Some(up) => at = up,
                    None => return u32::MAX,
                },
            }
        }
        u32::MAX
    }

    /// The sessions of the runs `origin` started that have not ended.
    pub fn open_runs_of(&self, origin: &str) -> Vec<String> {
        self.look(|run| (run.origin_session.as_deref() == Some(origin) && !run.state.is_final()).then(|| run.run_session.clone()))
    }

    fn look(&self, pick: impl Fn(&Run) -> Option<String>) -> Vec<String> {
        self.cells.lock().unwrap().values().filter_map(|cell| pick(&cell.run.lock().unwrap())).collect()
    }
}
