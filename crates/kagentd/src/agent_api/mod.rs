//! KAgent for other agents (agent-integration.md): the agent tokens, the door of `/api/agent/*`, what an agent may read and ask for.
//! `server.rs` mounts `routes::routes()` beside the nested API, so a path that is not one of these never sees an agent token, and
//! the owner's side of the tokens (`owner.rs`) is an ordinary route of the API.

pub mod allow;
pub mod door;
pub mod limits;
pub mod owner;
pub mod proposals;
pub mod read;
pub mod research;
pub mod routes;
pub mod run_tokens;
pub mod settings;
pub mod tokens;
pub mod wrap;
pub mod write;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_cli;
#[cfg(test)]
mod tests_mcp;
#[cfg(test)]
mod tests_mcp_signin;
#[cfg(test)]
mod tests_never;
#[cfg(test)]
mod tests_propose;
#[cfg(test)]
mod tests_read;
#[cfg(test)]
mod tests_walk;
#[cfg(test)]
mod tests_research;
#[cfg(test)]
mod tests_scorecard;
#[cfg(test)]
mod tests_workflows;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use kagent_core::agent::Agent;
use kagent_core::protocol::AgentEvent;
use serde::Serialize;
use tokio::sync::broadcast;

use crate::settings::Settings;

/// How many recent requests the window shows.
const RECENT: usize = 100;

/// A request of an outside agent, as Settings -> Agents lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub ts: chrono::DateTime<chrono::Utc>,
    pub token_id: String,
    pub token: String,
    pub route: String,
    pub status: u16,
}

/// What `AgentApi` needs of the daemon. The owner's API token is not here, and never reaches this module.
pub struct Deps {
    pub agent: Arc<Agent>,
    pub settings: Arc<RwLock<Settings>>,
    pub events: broadcast::Sender<AgentEvent>,
    pub version: &'static str,
    /// `<config>/agent-tokens.json`.
    pub tokens_path: PathBuf,
}

pub struct AgentApi {
    pub tokens: tokens::Tokens,
    pub limits: limits::Limits,
    pub proposals: proposals::Proposals,
    pub agent: Arc<Agent>,
    pub settings: Arc<RwLock<Settings>>,
    pub version: &'static str,
    events: broadcast::Sender<AgentEvent>,
    recent: Mutex<VecDeque<Recent>>,
}

impl AgentApi {
    pub fn new(d: Deps) -> Arc<Self> {
        Arc::new(Self {
            tokens: tokens::Tokens::load(d.tokens_path),
            limits: Default::default(),
            proposals: Default::default(),
            agent: d.agent,
            settings: d.settings,
            version: d.version,
            events: d.events,
            recent: Default::default(),
        })
    }

    /// A window reads `GET /api/agent-tokens` again.
    pub fn changed(&self) {
        let _ = self.events.send(AgentEvent::AgentsChanged);
    }

    /// The wrapping of one answer, with the daemon's redactor.
    pub fn wrap(&self) -> wrap::Wrap {
        let redact = self.agent.services().and_then(|s| s.redact.read().ok().and_then(|r| r.clone()));
        wrap::Wrap::new(redact)
    }

    /// Note one request: the recent list of the window, and the audit log (`kind: agent`, the token's name).
    pub fn note(&self, token: &tokens::TokenView, route: &str, status: u16) {
        {
            let mut recent = self.recent.lock().unwrap();
            recent.push_front(Recent { ts: chrono::Utc::now(), token_id: token.id.clone(), token: token.name.clone(), route: route.to_string(), status });
            recent.truncate(RECENT);
        }
        if let Some(audit) = self.agent.audit() {
            let data = serde_json::json!({"token": token.name, "tokenId": token.id, "route": route, "status": status});
            if let Err(e) = audit.append(kagent_core::audit::AuditKind::Agent, &format!("agent:{}", token.id), data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        self.changed();
    }

    pub fn recent(&self) -> Vec<Recent> {
        self.recent.lock().unwrap().iter().cloned().collect()
    }
}
