//! The calling conversation as the tool reads it: its folder and its stored messages (factory.md section 3.4 and 3.5).

use async_trait::async_trait;
use kagent_core::agent::Agent;
use std::sync::Weak;

/// What the tool reads of the calling conversation. The daemon's is the agent; a test gives its own.
#[async_trait]
pub trait Conversation: Send + Sync {
    /// The folder of the session, if it has one.
    async fn project(&self, session: &str) -> Option<String>;
}

pub(super) struct OfAgent(pub Weak<Agent>);

#[async_trait]
impl Conversation for OfAgent {
    async fn project(&self, session: &str) -> Option<String> {
        self.0.upgrade()?.project(session).await.ok().flatten()
    }
}
