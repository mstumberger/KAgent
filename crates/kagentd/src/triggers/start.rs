//! The engine behind the triggers: what `fire.rs` asks of it. A run is started unattended (triggers.md section 5): the owner's text as the
//! goal, the event only as the record, nothing approved for the owner.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Local;
use kagent_core::workflow::event::{Event, RunTrigger};
use kagent_core::workflow::{pins::hash_of, Run, RunState, StartRequest, TriggerStart};

use super::fire::{RunStarter, Started};
use super::Trigger;
use crate::runs::Runs;
use crate::server::HttpError;

pub struct EngineStarter(pub Arc<Runs>);

fn started(run: Run) -> Option<Started> {
    let trigger = run.trigger?;
    let finished = run.state.is_final().then(|| run.updated_at.with_timezone(&Local));
    Some(Started { id: run.id, key: trigger.key, started: run.created_at.with_timezone(&Local), finished, failed: matches!(run.state, RunState::Failed | RunState::Stopped) })
}

#[async_trait]
impl RunStarter for EngineStarter {
    fn definition_hash(&self, workflow: &str) -> Result<String, String> {
        self.0.usable(workflow).map(|d| hash_of(&d))
    }

    async fn start(&self, t: &Trigger, event: &Event, depth: u32) -> Result<String, String> {
        let project = crate::project_api::check(&t.project).await.map_err(|HttpError(_, _, m)| m)?.to_string_lossy().to_string();
        let origin = RunTrigger { id: t.id.clone(), key: event.key(), depth };
        let request = StartRequest {
            workflow: t.workflow.clone(),
            project,
            goal: t.goal.clone(),
            origin_session: None,
            ticket: None,
            models: Default::default(),
            schedule: None,
            attended: false,
            desk: false,
            trigger: Some(TriggerStart { origin, definition_hash: t.definition_hash.clone() }),
            event: Some(event.clone()),
        };
        self.0.engine.start_run(request).await.map(|run| run.id).map_err(|e| e.to_string())
    }

    fn runs(&self, trigger: &str) -> Vec<Started> {
        self.0.engine.list(None).into_iter().filter(|r| r.trigger.as_ref().is_some_and(|t| t.id == trigger)).filter_map(started).collect()
    }
}
