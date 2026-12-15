//! The calling conversation as the tool reads it: its folder and its stored messages (factory.md section 3.4 and 3.5).

use async_trait::async_trait;
use kagent_core::agent::Agent;
use kagent_core::protocol::Message;
use std::sync::Weak;

/// What the tool reads of the calling conversation. The daemon's is the agent; a test gives its own.
#[async_trait]
pub trait Conversation: Send + Sync {
    /// The folder of the session, if it has one.
    async fn project(&self, session: &str) -> Option<String>;
    /// The stored messages, oldest first; `None` when they cannot be read.
    async fn messages(&self, session: &str) -> Option<Vec<Message>>;
}

pub(super) struct OfAgent(pub Weak<Agent>);

#[async_trait]
impl Conversation for OfAgent {
    async fn project(&self, session: &str) -> Option<String> {
        self.0.upgrade()?.project(session).await.ok().flatten()
    }

    async fn messages(&self, session: &str) -> Option<Vec<Message>> {
        self.0.upgrade()?.messages(session).await.ok()
    }
}
