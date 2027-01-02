//! The engine behind the triggers: what `fire.rs` asks of it. A run is started unattended (triggers.md section 5): the owner's text as the
//! goal, the event only as the record, nothing approved for the owner.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Local;
use kagent_core::permission::PermissionMode;
use kagent_core::workflow::approval::Approval;
use kagent_core::workflow::event::{Event, RunTrigger};
use kagent_core::workflow::flow::{FlowBy, FlowStart, StartBy};
use kagent_core::workflow::push_names::DEFAULT_PREFIX;
use kagent_core::workflow::{Run, RunState, StartRequest, TriggerStart};

use super::fire::{RunStarter, Started};
use super::Trigger;
use crate::tasks::store::Target;
use crate::runs::Runs;
use crate::server::HttpError;

pub struct EngineStarter(pub Arc<Runs>);

fn started(run: Run) -> Option<Started> {
    let trigger = run.trigger?;
    let finished = run.state.is_final().then(|| run.updated_at.with_timezone(&Local));
    Some(Started { id: run.id, key: trigger.key, started: run.created_at.with_timezone(&Local), finished, failed: matches!(run.state, RunState::Failed | RunState::Stopped) })
}

/// `RunStarter::pushed_by` over the records of the runs: what the push step pushed, and the branches of their worktrees. The deepest counts.
pub(super) fn pushed_by(runs: &[Run], depth: impl Fn(&Run) -> u32, prefix: &str, branch: &str, commit: &str) -> Option<u32> {
    let pushed = |run: &Run| run.pushes.iter().any(|e| e.pushed.as_deref() == Some(commit) || e.facts.as_ref().is_some_and(|f| f.branch == branch || f.sha == commit));
    let made = |run: &Run| run.tasks.iter().any(|t| t.worktree.as_ref().is_some_and(|w| w.branch == branch)) || run.joined.as_ref().is_some_and(|j| j.branch == branch);
    let known = runs.iter().filter(|r| pushed(r) || made(r)).map(depth).max();
    let of_a_run = [prefix, DEFAULT_PREFIX].iter().any(|p| branch.strip_prefix(p).is_some_and(|rest| rest.starts_with("run_")));
    known.or((!of_a_run).then_some(0))
}

#[async_trait]
impl RunStarter for EngineStarter {
    fn approval(&self, target: Target, project: &str) -> Result<Approval, String> {
        match target {
            Target::Workflow(name) => self.0.usable(name).map(|d| self.0.engine.approval(&d, project)),
            Target::Flow(name) => self.0.usable_flow(name, StartBy::Trigger).map(|d| self.0.engine.flow_approval(&d, project)),
        }
    }

    fn mode(&self) -> PermissionMode {
        self.0.engine.agent().permissions().mode()
    }

    async fn start(&self, t: &Trigger, event: &Event, depth: u32) -> Result<String, String> {
        let project = crate::project_api::check(&t.project).await.map_err(|HttpError(_, _, m)| m)?.to_string_lossy().to_string();
        let origin = RunTrigger { id: t.id.clone(), key: event.key(), depth };
        let approved = TriggerStart { origin, approved: Approval { hash: t.definition_hash.clone(), parts: t.approved.clone(), ..Default::default() }, mode: t.permission_mode };
        if let Target::Flow(name) = t.target() {
            let start = FlowStart { flow: name.into(), project, goal: t.goal.clone(), origin_session: None, by: FlowBy::Trigger(Box::new((approved, event.clone()))) };
            return self.0.engine.start_flow(start).await.map(|run| run.id).map_err(|e| e.to_string());
        }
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
            trigger: Some(approved),
            event: Some(event.clone()),
        };
        self.0.engine.start_run(request).await.map(|run| run.id).map_err(|e| e.to_string())
    }

    fn pushed_by(&self, branch: &str, commit: &str) -> Option<u32> {
        pushed_by(&self.0.engine.list(None), |r| self.depth(r), &self.0.engine.config().push.prefix, branch, commit)
    }

    fn depth(&self, run: &Run) -> u32 {
        self.0.engine.trigger_depth(run)
    }

    fn runs(&self, trigger: &str) -> Vec<Started> {
        self.0.engine.list(None).into_iter().filter(|r| r.trigger.as_ref().is_some_and(|t| t.id == trigger)).filter_map(started).collect()
    }
}
