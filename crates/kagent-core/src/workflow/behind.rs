//! Runs and comparisons a Paired device started (remote.md section 10.2): they stop with the device, also when it was revoked while the
//! daemon was down.

use std::sync::Arc;

use super::engine::{Engine, EngineError};
use super::model::RunState;
use crate::audit::remote::{self, Pick, RemoteOrigin, Stay, REVOKED};

impl Engine {
    /// The owner's words, or the orchestrator's, go into the run `id`. When a device is behind them and the run is not its own, each worker of
    /// the run works with it behind its calls from now on, one that starts later too. Called before anyone can read the words.
    pub(super) fn heard(&self, id: &str) -> Result<(), EngineError> {
        let Some(by) = remote::words() else { return Ok(()) };
        let sessions = self.modify(id, |r| {
            if r.started_by.as_ref().is_some_and(|own| own.device == by.device) {
                return Vec::new();
            }
            remote::join(&mut r.words, Some(by.clone()));
            r.planner_session.iter().cloned().chain(r.tasks.iter().flat_map(|t| t.workers.iter().map(|w| w.session.clone()))).collect()
        })?;
        let running: Vec<String> = self.workers.lock().unwrap().iter().filter(|(_, (run, _))| run == id).map(|(s, _)| s.clone()).collect();
        sessions.iter().chain(&running).for_each(|session| self.words_to(id, session));
        Ok(())
    }

    /// The worker `session` has the devices behind it that wrote into its run.
    pub(super) fn words_to(&self, id: &str, session: &str) {
        for by in self.get(id).map(|r| r.words).unwrap_or_default() {
            self.agent.wrote_to_worker(session, by);
        }
    }

    /// Stop the comparisons and runs that are not over and were started by a device `pick` names. A comparison counts once, with its candidates, and a
    /// backtest once, with its replay.
    pub async fn stop_started_by(self: &Arc<Self>, pick: Pick<'_>) -> usize {
        let mut stopped = 0;
        for c in self.list_comparisons(None).iter().filter(|c| pick(c.started_by.as_ref())) {
            stopped += usize::from(self.stop_comparison_for(&c.id, REVOKED).await.is_ok());
        }
        for t in self.list_backtests().iter().filter(|t| t.state.is_open() && pick(t.started_by.as_ref())) {
            stopped += usize::from(self.stop_backtest_for(&t.id, REVOKED).await.is_ok());
        }
        for run in self.list(None).iter().filter(|r| pick(r.started_by.as_ref())) {
            stopped += usize::from(self.stop_run_for(&run.id, REVOKED).await.is_ok());
        }
        stopped
    }

    /// At daemon start, once the Paired devices are known: work read back from the disk belongs to the stay its device has now. `None`: the
    /// device is out, and its work stops. Until this ran no run of a device goes on. How many were stopped.
    pub async fn adopt(self: &Arc<Self>, stay_of: impl Fn(&str) -> Option<Stay>) -> usize {
        let renew = |by: &mut RemoteOrigin| {
            by.stay = stay_of(&by.device).unwrap_or_else(|| {
                let over = Stay::default();
                over.end();
                over
            });
        };
        self.comparisons.lock().unwrap().values_mut().filter_map(|c| c.started_by.as_mut()).for_each(renew);
        self.backtests.lock().unwrap().values_mut().filter_map(|b| b.started_by.as_mut()).for_each(renew);
        let mut parked = Vec::new();
        for cell in self.cells.lock().unwrap().values() {
            let mut run = cell.run.lock().unwrap();
            run.started_by.iter_mut().for_each(renew);
            run.words.iter_mut().for_each(renew);
            if run.state == RunState::Parked && run.started_by.is_some() {
                parked.push(run.id.clone());
            }
        }
        let stopped = self.stop_started_by(&|by| by.is_some_and(|by| by.stay.is_over())).await;
        // A run that was stopped just now is not parked any more, and its driver ends at once.
        parked.iter().for_each(|id| self.spawn_driver(id));
        stopped
    }
}
