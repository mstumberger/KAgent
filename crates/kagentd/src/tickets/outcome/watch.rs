//! Where outcomes come from (factory.md section 6.1): the build runs the owner's go started, followed on `runUpdated`, and the desk's
//! end of a plan run (`Outcomes::plan_ended`).

use std::sync::Arc;

use chrono::Utc;
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::{Engine, Run};
use tokio::sync::broadcast;

use super::{make, Outcomes};
use crate::tickets::desk::{go::BUILD_WORKFLOW, Entry};

/// A run that changed longer ago than this when the daemon starts gives no outcome any more.
const STALE_HOURS: i64 = 24;

impl Outcomes {
    /// The desk's state after a plan run ended (or was cut off by a restart).
    pub fn plan_ended(&self, entry: &Entry) {
        let Ok(t) = self.tickets.get(&entry.key) else { return };
        if let Some(o) = make::of_plan(&t, entry) {
            self.record(o);
        }
    }

    /// A run changed: an outcome when it is the build of a ticket and its state is one the owner waits for.
    pub fn run_changed(&self, run: &Run) {
        if run.workflow != BUILD_WORKFLOW {
            return;
        }
        let Some(key) = run.ticket.as_deref() else { return };
        let Ok(t) = self.tickets.get(key) else { return };
        if let Some(o) = make::of_run(&t, run) {
            self.record(o);
        }
    }

    /// Follow the runs: once now (a build that ended while the daemon was stopped), then on every `runUpdated`.
    pub fn follow(self: &Arc<Self>, engine: Arc<Engine>, mut events: broadcast::Receiver<AgentEvent>) {
        let me = self.clone();
        tokio::spawn(async move {
            let since = Utc::now() - chrono::Duration::hours(STALE_HOURS);
            for run in engine.list(None).into_iter().filter(|r| r.updated_at >= since) {
                me.run_changed(&run);
            }
            loop {
                match events.recv().await {
                    Ok(AgentEvent::RunUpdated { run_id, .. }) => {
                        if let Some(run) = engine.get(&run_id) {
                            me.run_changed(&run);
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        for run in engine.list(None).into_iter().filter(|r| r.updated_at >= since) {
                            me.run_changed(&run);
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }
}
