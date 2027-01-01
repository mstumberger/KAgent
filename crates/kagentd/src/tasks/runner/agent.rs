//! The runner's side of the real agent: a run's session, its turn, its cards and what it started (moved from tasks/runner.rs).

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::agent::Agent;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia};
use kagent_core::protocol::{AgentEvent, Role, Via};
use kagent_core::session::context_off::ContextOff;
use kagent_core::session::SessionOrigin;
use kagent_core::workflow::Engine;
use tokio::sync::broadcast;

use super::{TaskRunner, TurnEnd};
use crate::tasks::store::SessionPolicy;

/// The agent of the daemon.
pub struct AgentRunner {
    pub agent: Arc<Agent>,
    /// The workflow runs, to follow a run to the conversation that started it; none in the tests that start no run.
    pub runs: Option<Arc<Engine>>,
    /// An unattended run that ends lets its local model go (footprint.md section 7.4).
    pub keeper: Option<Arc<crate::local_models::keeper::Keeper>>,
    pub events: broadcast::Sender<AgentEvent>,
}

#[async_trait]
impl TaskRunner for AgentRunner {
    async fn session(&self, policy: SessionPolicy, title: &str, existing: Option<&str>) -> anyhow::Result<String> {
        match (policy, existing) {
            (SessionPolicy::Reuse, Some(id)) if self.agent.store().meta(id).await.is_ok() => Ok(id.to_string()),
            _ => Ok(self.agent.store().create_with(&format!("Task: {title}"), SessionOrigin::Task, None).await?.id),
        }
    }

    async fn leave_out(&self, session: &str, off: &ContextOff) -> anyhow::Result<()> {
        Ok(self.agent.add_context_off(session, off).await?)
    }

    async fn send(&self, session: &str, prompt: &str) -> anyhow::Result<()> {
        if let Some(k) = &self.keeper {
            k.task_started();
        }
        self.agent.send(session, prompt.to_string(), Via::Task).await.map(|_| ())
    }

    async fn wait_idle(&self, session: &str) -> TurnEnd {
        let result = self.agent.wait_idle(session).await;
        if let Some(k) = &self.keeper {
            k.task_ended_now();
        }
        let messages = self.agent.messages(session).await.unwrap_or_default();
        let last = messages.iter().rev().find(|m| m.role == Role::Assistant && !m.content.trim().is_empty()).map(|m| m.content.trim().to_string()).unwrap_or_default();
        // The last assistant message is this turn's answer when it ends the text the
        // turn streamed; else the turn's own text (a reused session whose turn said
        // nothing must not show the answer of the run before).
        let streamed = result.text.trim().to_string();
        let text = if streamed.is_empty() || last.is_empty() {
            streamed
        } else if streamed.ends_with(&last) {
            last
        } else {
            streamed
        };
        TurnEnd { status: result.status, error: result.error, text }
    }

    async fn cancel(&self, session: &str) -> bool {
        self.agent.cancel(session).await
    }

    async fn deny(&self, request_id: &str, reason: &str) -> bool {
        self.agent.broker().resolve(request_id, ApprovalDecision::Deny { reason: Some(reason.to_string()) }, ApprovalVia::Rule)
    }

    async fn parent_of(&self, session: &str) -> Option<String> {
        self.agent.parent_of(session).or_else(|| self.runs.as_ref()?.origin_of(session))
    }

    async fn open_children(&self, session: &str) -> Vec<String> {
        let mut open: Vec<String> = self.agent.children_of(session).into_iter().filter(|c| !c.status.ended()).map(|c| c.id).collect();
        open.extend(self.runs.iter().flat_map(|runs| runs.open_runs_of(session)));
        open
    }

    fn waiting_cards(&self) -> Vec<ApprovalRequest> {
        self.agent.broker().pending()
    }

    fn events(&self) -> broadcast::Receiver<AgentEvent> {
        self.events.subscribe()
    }
}
