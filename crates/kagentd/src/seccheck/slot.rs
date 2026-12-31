//! The one run slot of a target (security-checks.md section 7): who holds it, Stop, and the end of what a phone started when that phone is
//! out (section 22.3 P7, remote.md section 10.2).

use std::sync::Arc;

use kagent_core::audit::remote::{self, Pick, RemoteOrigin};
use tokio_util::sync::CancellationToken;

use super::{internal, signs_run, Refusal, SecCheck};

/// What holds the slot of a target.
pub(super) struct Going {
    /// The run, or `signs_run::SLOT`.
    pub run: String,
    pub stop: CancellationToken,
    /// The Paired device that started it.
    by: Option<RemoteOrigin>,
}

/// Holds the one run slot of a target until it is dropped.
pub(super) struct Slot {
    sec: Arc<SecCheck>,
    target: String,
    cancel: CancellationToken,
}

impl Slot {
    /// Cancelled when the run is stopped, or when a pass of the attack signs is no longer wanted.
    pub(super) fn token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub(super) async fn stopped(&self) {
        self.cancel.cancelled().await;
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.sec.running().remove(&self.target);
    }
}

/// Why a run that was stopped has ended, as its check says it.
pub(super) fn why_stopped() -> String {
    if remote::is_out(&remote::current()) { remote::REVOKED } else { "stopped" }.into()
}

impl SecCheck {
    pub fn is_running(&self, target: &str) -> bool {
        self.running().contains_key(target)
    }

    pub(super) fn claim(self: &Arc<Self>, target: &str, run_id: &str) -> Result<Slot, Refusal> {
        let mut running = self.running();
        if let Some(going) = running.get(target) {
            let why = if going.run == signs_run::SLOT { "KAgent is reading this server's logs just now: try again in a minute" } else { "a run of this target is going on" };
            return Err(Refusal::new("busy", why));
        }
        let (stop, by) = (CancellationToken::new(), remote::current());
        // Under the lock a revoke searches by: either it finds the entry, or the stay is seen to be over here.
        if remote::is_out(&by) {
            return Err(Refusal::new("stopped", remote::REVOKED));
        }
        running.insert(target.to_string(), Going { run: run_id.to_string(), stop: stop.clone(), by });
        Ok(Slot { sec: self.clone(), target: target.to_string(), cancel: stop })
    }

    /// Stops the passes of the attack signs over every target that `wanted` no longer names: their ssh is killed.
    pub(super) fn stop_passes(&self, wanted: impl Fn(&str) -> bool) {
        for (target, going) in self.running().iter() {
            if going.run == signs_run::SLOT && !wanted(target) {
                going.stop.cancel();
            }
        }
    }

    /// Ends a run at once; its check is `skipped (stopped)`.
    pub fn stop(&self, run_id: &str) -> Result<&'static str, Refusal> {
        if let Some(going) = self.running().values().find(|g| g.run == run_id && g.run != signs_run::SLOT) {
            going.stop.cancel();
            return Ok("stopped");
        }
        match self.store.run(run_id).map_err(internal)? {
            Some(_) => Err(Refusal::new("not_running", "this run has ended")),
            None => Err(Refusal::new("not_found", "no run has this id")),
        }
    }

    /// Stops the runs of the devices `pick` names; how many.
    pub fn stop_started_by(&self, pick: Pick) -> usize {
        self.running().values().filter(|g| pick(g.by.as_ref())).map(|g| g.stop.cancel()).count()
    }
}
