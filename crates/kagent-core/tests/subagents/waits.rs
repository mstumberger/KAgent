//! The subagent tools of the rig: all as they are, `agent_wait` with a sign that a call of it waits. Part of `rig.rs`.

use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use kagent_core::tools::agents::AgentAccess;
use serde_json::Value;
use tokio::sync::Notify;

/// `agent_wait` as it is, which says when a call of it is waiting: its first poll came back pending, so it has looked at
/// its children and found one that has not ended. A request of the model that asks for the call does not say that yet.
struct SaysItWaits {
    inner: Arc<dyn Tool>,
    waiting: Arc<Notify>,
}

#[async_trait]
impl Tool for SaysItWaits {
    fn contract(&self) -> &ToolContract {
        self.inner.contract()
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let mut call = self.inner.call(input, ctx);
        match futures::poll!(&mut call) {
            std::task::Poll::Ready(done) => done,
            std::task::Poll::Pending => {
                self.waiting.notify_one();
                call.await
            }
        }
    }
}

/// Register the subagent tools in `tools`; the `Notify` is told when a call of `agent_wait` waits.
pub fn register(access: &AgentAccess, tools: &mut ToolRegistry) -> Arc<Notify> {
    let mut agents = ToolRegistry::new();
    access.register(&mut agents);
    let waiting = Arc::new(Notify::new());
    for spec in agents.specs() {
        let mut tool = agents.get(&spec.name).unwrap();
        if spec.name == "agent_wait" {
            tool = Arc::new(SaysItWaits { inner: tool, waiting: waiting.clone() });
        }
        tools.register(tool);
    }
    waiting
}
