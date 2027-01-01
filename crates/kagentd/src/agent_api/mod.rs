//! KAgent for other agents (agent-integration.md): the agent tokens, the door of `/api/agent/*`, what an agent may read and ask for.
//! `server.rs` mounts `routes::routes()` beside the nested API, so a path that is not one of these never sees an agent token, and
//! the owner's side of the tokens (`owner.rs`) is an ordinary route of the API.

pub mod allow;
pub mod door;
pub mod flood;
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
mod tests_flood;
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
mod tests_seccheck;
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
    /// Slows, then locks a token that floods, and wrong tokens (agent-integration.md section 3.2).
    pub flood: flood::Flood,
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
            flood: Default::default(),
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

    /// A count was just locked (agent-integration.md section 3.2): one audit record, the window reads the list again, and the owner
    /// is told once, with a button that unlocks it.
    pub fn locked(&self, lock: &flood::Locked) {
        if let Some(audit) = self.agent.audit() {
            let data = serde_json::json!({"token": lock.name, "tokenId": lock.key, "lock": true, "secs": lock.secs, "level": lock.level});
            if let Err(e) = audit.append(kagent_core::audit::AuditKind::Agent, &format!("agent:{}", lock.key), data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        tracing::warn!(token = %lock.key, secs = lock.secs, level = lock.level, "agent door: a count was locked");
        if lock.tell {
            let minutes = lock.secs.div_ceil(60);
            let length = if minutes == 1 { "1 minute".to_string() } else { format!("{minutes} minutes") };
            let text = if lock.key == flood::WRONG {
                format!("Wrong agent tokens: too many in a minute. Unknown tokens are refused for {length}; real agent tokens still work.")
            } else {
                format!("Agent token '{}' kept running into its limits and is locked for {length}.", lock.name)
            };
            let notice = AgentEvent::keyed_notice("warn", text, format!("agent-lock:{}", lock.key)).with_action("Unlock", &format!("/api/agent-tokens/{}/unlock", lock.key), serde_json::json!({}));
            let _ = self.events.send(notice);
        }
        self.changed();
    }

    pub fn recent(&self) -> Vec<Recent> {
        self.recent.lock().unwrap().iter().cloned().collect()
    }
}
