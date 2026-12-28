//! Runs and comparisons a Paired device started (remote.md section 10.2): they stop with the device, also when it was revoked while the
//! daemon was down.

use std::sync::Arc;

use super::engine::Engine;
use super::model::RunState;
use crate::audit::remote::{Pick, RemoteOrigin, Stay, REVOKED};

impl Engine {
    /// Stop the comparisons and runs that are not over and were started by a device `pick` names. A comparison counts once, with its candidates.
    pub async fn stop_started_by(self: &Arc<Self>, pick: Pick<'_>) -> usize {
        let mut stopped = 0;
        for c in self.list_comparisons(None).iter().filter(|c| pick(c.started_by.as_ref())) {
            stopped += usize::from(self.stop_comparison_for(&c.id, REVOKED).await.is_ok());
        }
        for run in self.list(None).iter().filter(|r| pick(r.started_by.as_ref())) {
            stopped += usize::from(self.stop_run_for(&run.id, REVOKED).await.is_ok());
        }
        stopped
    }

    /// At daemon start, once the Paired devices are known: work read back from the disk belongs to the stay its device has now. `None`: the
    /// device is out, and its work stops. Until this ran no run of a device goes on. How many were stopped.
    pub async fn adopt(self: &Arc<Self>, stay_of: impl Fn(&str) -> Option<Stay>) -> usize {
        let renew = |by: &mut Option<RemoteOrigin>| {
            if let Some(by) = by.as_mut() {
                by.stay = stay_of(&by.device).unwrap_or_else(|| {
                    let over = Stay::default();
                    over.end();
                    over
                });
            }
        };
        self.comparisons.lock().unwrap().values_mut().for_each(|c| renew(&mut c.started_by));
        let mut parked = Vec::new();
        for cell in self.cells.lock().unwrap().values() {
            let mut run = cell.run.lock().unwrap();
            renew(&mut run.started_by);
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
