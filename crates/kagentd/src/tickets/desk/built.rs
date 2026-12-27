//! The end of a build (factory.md section 5.4): the desk follows the runs, and when the run of a ticket in `building` has ended the
//! phase becomes `built`, so the ticket can be planned again or dropped. Looked at once at start too: a build that ended while the
//! daemon was stopped, or whose run cannot be read any more, frees its ticket as well.

use std::sync::Arc;

use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::{Run, RunState};
use tokio::sync::broadcast;

use super::{store::Phase, Desk};

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}

/// How the build in run `id` ended, in the ticket's words. `None`: the run has not ended.
fn ending(id: &str, run: Option<&Run>) -> Option<String> {
    let Some(run) = run else { return Some(format!("The build ended: run {id} cannot be read any more.")) };
    let how = match run.state {
        RunState::Done => return Some(format!("The build ended: run {id} is done.")),
        RunState::Failed => "failed",
        RunState::Stopped => "was stopped",
        _ => return None,
    };
    let why = if run.reason.is_empty() { String::new() } else { format!(": {}", cut(&run.reason, 300)) };
    Some(format!("The build ended: run {id} {how}{why}."))
}

impl Desk {
    /// Follow the builds: every `building` ticket once now, then on every `runUpdated`.
    pub fn follow_builds(self: &Arc<Self>, mut events: broadcast::Receiver<AgentEvent>) {
        let me = self.clone();
        tokio::spawn(async move {
            me.sweep_builds().await;
            loop {
                match events.recv().await {
                    Ok(AgentEvent::RunUpdated { run_id, .. }) => {
                        let ticket = me.engine.get().and_then(|e| e.get(&run_id)).and_then(|r| r.ticket);
                        if let Some(key) = ticket {
                            me.build_ended(&key).await;
                        }
                        // A run that ended or goes on may free the queue (section 12.5).
                        me.wake();
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        me.sweep_builds().await;
                        me.wake();
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }

    async fn sweep_builds(&self) {
        for e in self.files.all().into_iter().filter(|e| e.phase == Phase::Building) {
            self.build_ended(&e.key).await;
        }
    }

    /// `key` is `built` when it is `building` and the run it waits for (no other run of the ticket) has ended.
    async fn build_ended(&self, key: &str) {
        // Under the desk's lock: a go that is still saving `building` is waited for.
        let _guard = self.lock.lock().await;
        let Some(mut e) = self.files.load(key).filter(|e| e.phase == Phase::Building) else { return };
        let Some(engine) = self.engine.get() else { return };
        let Some(id) = e.build_run.clone() else { return };
        let Some(reason) = ending(&id, engine.get(&id).as_ref()) else { return };
        e.phase = Phase::Built;
        e.reason = reason.clone();
        // The note changes the ticket too, so the open page reads the desk again.
        if let Err(err) = self.save(&mut e, Some(reason)) {
            tracing::warn!(key, "the end of the build was not saved: {}", err.message());
        }
    }
}
