//! The source "a run ended" (triggers.md section 7): `runUpdated`, as the tickets of a run listen to it. A run that had ended before the
//! daemon started is no event.

use std::collections::HashSet;
use std::sync::Arc;

use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::event::{Event, Outcome};
use kagent_core::workflow::{worktree::clean_line, Engine, Run, RunState};
use serde_json::Value;
use tokio::sync::broadcast;

use super::fire::Triggers;
use super::Source;

/// Whether the record of a run is one of a real run: not a candidate of a comparison, not a replay and not a graph flow's. `backtest` is read from the JSON
/// (triggers.md section 7, workflows.md section 32.4); any value of it but `false` or `null` counts.
pub(super) fn real(record: &Value) -> bool {
    let set = |field: &str| !matches!(record.get(field), None | Some(Value::Null | Value::Bool(false)));
    !set("compare") && !set("backtest") && !set("flow")
}

/// The record of a real run that ended. Its title can come from a model: one line, cut.
pub(super) fn event_of(run: &Run) -> Option<Event> {
    let outcome = match run.state {
        RunState::Done => Outcome::Done,
        RunState::Failed => Outcome::Failed,
        RunState::Stopped => Outcome::Stopped,
        _ => return None,
    };
    if !serde_json::to_value(run).is_ok_and(|r| real(&r)) {
        return None;
    }
    let title = Some(clean_line(&run.title, 300)).filter(|t| !t.is_empty()).unwrap_or_else(|| "no title".into());
    Some(Event::Run { run: run.id.clone(), workflow: run.workflow.clone(), outcome, project: run.project.clone(), title })
}

impl Triggers {
    /// A run ended: the event of every trigger with this source, then the events that waited for a run to end.
    pub(super) async fn run_ended(&self, run: &Run) {
        // The end of a graph flow is no event (flows.md section 2.7), but it makes room for what waited for a run to end.
        let event = event_of(run);
        if event.is_none() && run.flow.is_none() {
            return;
        }
        let depth = run.trigger.as_ref().map_or(0, |t| t.depth);
        for t in self.store.list() {
            if let Some(event) = event.as_ref().filter(|_| matches!(t.source, Source::Run { .. })) {
                self.handle(&t.id, event, depth).await;
            }
            self.retry_kept(&t.id).await;
        }
    }

    pub fn follow_runs(self: &Arc<Self>, engine: Arc<Engine>, mut events: broadcast::Receiver<AgentEvent>) {
        let me = self.clone();
        // Taken before the task starts, so a run that ends from here on is seen.
        let mut ended: HashSet<String> = engine.list(None).into_iter().filter(|r| r.state.is_final()).map(|r| r.id).collect();
        tokio::spawn(async move {
            loop {
                let changed: Vec<Run> = match events.recv().await {
                    Ok(AgentEvent::RunUpdated { run_id, .. }) => engine.get(&run_id).into_iter().collect(),
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(_)) => engine.list(None),
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                for run in changed {
                    if !run.state.is_final() {
                        // Continued after its end: the next end is looked at again, and its key decides.
                        ended.remove(&run.id);
                    } else if ended.insert(run.id.clone()) {
                        me.run_ended(&run).await;
                    }
                }
            }
        });
    }
}
