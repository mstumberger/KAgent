//! From a run to the conversation that started it and back: the policy of an unattended task follows these links (agents.md section 2c).

use super::*;

impl Engine {
    /// The conversation that started the run whose session is `run_session`; `None` for another session and for a run nobody's
    /// conversation started.
    pub fn origin_of(&self, run_session: &str) -> Option<String> {
        self.look(|run| (run.run_session == run_session).then(|| run.origin_session.clone()).flatten()).pop()
    }

    /// The sessions of the runs `origin` started that have not ended.
    pub fn open_runs_of(&self, origin: &str) -> Vec<String> {
        self.look(|run| (run.origin_session.as_deref() == Some(origin) && !run.state.is_final()).then(|| run.run_session.clone()))
    }

    fn look(&self, pick: impl Fn(&Run) -> Option<String>) -> Vec<String> {
        self.cells.lock().unwrap().values().filter_map(|cell| pick(&cell.run.lock().unwrap())).collect()
    }
}
