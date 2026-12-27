//! The scorecard of the engine: attach it, backfill it and read it as text (moved from engine.rs).

use std::sync::Arc;

use super::Engine;

impl Engine {
    /// Attach the scorecard: the rows of every run that ends from now on are recorded in it.
    pub fn set_scorecard(&self, scorecard: Arc<super::super::scorecard::Scorecard>) {
        *self.scorecard.lock().unwrap() = Some(scorecard);
    }

    pub fn scorecard(&self) -> Option<Arc<super::super::scorecard::Scorecard>> {
        self.scorecard.lock().unwrap().clone()
    }

    /// Once per data folder: rows for the stored runs that ended before scorecards existed (workflows.md section 18.8). The marker file stays after
    /// the owner's Reset, so a Reset is never undone by the next start. How many rows were added; nothing without a scorecard or after the first time.
    pub fn backfill_scorecard(&self) -> usize {
        let Some(sc) = self.scorecard() else { return 0 };
        let marker = sc.path().with_extension("backfilled");
        if marker.exists() {
            return 0;
        }
        let (runs, _) = self.store.load_all();
        let added = sc.backfill(&runs);
        if let Err(e) = crate::atomic::write(&marker, format!("{} rows from {} runs\n", added, runs.len()).as_bytes()) {
            tracing::warn!("the scorecard backfill could not be marked as done: {e}");
        }
        added
    }

    /// The scorecard as the text of `workflow_status` (read only), for a workflow and a window of days.
    pub fn scorecard_text(&self, workflow: Option<String>, days: Option<u32>) -> String {
        self.scorecard_text_in(None, workflow, days)
    }

    /// As `scorecard_text`, for the turn of `session`: rows of runs it may not receive are left out (routes.md section 12.11). A row of
    /// a run that is gone cannot be attributed to a project and stays: it holds counts and names of workers and models only.
    pub fn scorecard_text_in(&self, session: Option<&str>, workflow: Option<String>, days: Option<u32>) -> String {
        let Some(sc) = self.scorecard() else { return "There is no scorecard on this daemon.\n".into() };
        let (mut rows, _) = sc.snapshot();
        if let Some(session) = session {
            rows.retain(|r| self.get(&r.run).is_none_or(|run| self.may_receive_run(session, &run.project)));
        }
        let filter = super::super::scorecard::Filter { workflow: workflow.filter(|w| !w.trim().is_empty()), days: days.filter(|d| (1..=3650).contains(d)), by_class: true, comparison: super::super::scorecard::Mix::Exclude, backtests: false };
        super::super::scorecard::table(&super::super::scorecard::groups(&rows, &filter, self.now().timestamp()))
    }
}
