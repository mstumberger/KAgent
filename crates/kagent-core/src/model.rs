//! The model port. `kagent-providers` implements it for every API type; the agent loop
//! only sees this trait, so tests can drive the loop with a scripted model.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::protocol::{Message, ToolCall, Usage};
use crate::tool::ToolSpec;

/// Who a model call is for (usage.md section 2): the usage counters keep it per call. The loop sets it for a
/// turn with `CALL_SOURCE.scope`; a call outside a turn is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CallSource {
    Chat,
    Voice,
    Subagent,
    Task,
    #[default]
    Other,
}

impl CallSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Voice => "voice",
            Self::Subagent => "subagent",
            Self::Task => "task",
            Self::Other => "other",
        }
    }

    /// The source of the turn a message started (text, Telegram, the watch and notes are the owner's chat).
    pub fn of_via(via: crate::protocol::Via) -> Self {
        use crate::protocol::Via;
        match via {
            Via::Text | Via::Telegram | Via::Watch | Via::Note => Self::Chat,
            Via::Voice => Self::Voice,
            Via::Task => Self::Task,
            Via::Agent => Self::Subagent,
        }
    }
}

tokio::task_local! {
    /// The source of the model calls of the running task (usage.md section 2).
    pub static CALL_SOURCE: CallSource;
}

/// The source of the calls made now: the turn's, else `Other`.
pub fn current_source() -> CallSource {
    CALL_SOURCE.try_with(|s| *s).unwrap_or_default()
}

tokio::task_local! {
    /// The project folder the model calls of the running task are made for (routes.md section 12.3): the provider layer refuses a
    /// provider the project's rule does not allow. The turn sets it from its session's folder, and again around each request from the
    /// folder read then (an inner scope wins); helpers outside a turn (a title, a compaction by hand) set it from their session.
    pub static CALL_PROJECT: Option<String>;
}

/// The start of the sentence of a request a project's provider rule refused (routes.md section 12.5).
pub const NOT_SENT: &str = "not sent: ";

/// Whether an error is a refusal by a project's provider rule: never a provider's failure, so it is neither retried, compacted, cooled
/// down nor moved to the next entry of a route (the walk left the refused entries out already).
pub fn is_rule_refusal(error: &str) -> bool {
    error.contains("not sent: project ") || error.contains("not sent: the project rules")
}

/// The project of the calls made now, if any.
pub fn current_project() -> Option<String> {
    CALL_PROJECT.try_with(|p| p.clone()).ok().flatten().filter(|p| !p.trim().is_empty())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    /// A JSON schema the answer must follow (workflows.md section 3.2): sent as Ollama's `format`, or as `response_format` to a model whose
    /// config says `supportsJsonSchema`, and to no other provider. Never read from or written to a file.
    #[serde(skip)]
    pub response_schema: Option<Value>,
    /// How long a local Ollama model stays loaded after this request ("30s", "10m", "0"): a one-off caller (a title, an image read) says
    /// "30s"; none lets the keeper decide (docs/specs/footprint.md section 7.4). Never read from or written to a file. Ollama only: a
    /// request to a llama.cpp router never carries it (local-models.md section 13C.4); it goes with the keeper in stage E.
    #[serde(skip)]
    pub keep_alive: Option<String>,
    /// The model in use wants the reasoning of earlier answers back (`replayReasoning`): only then the reasoning stored on messages is counted
    /// toward the context (local-models.md section 13E.3). Set by the daemon from the model's config; never read from or written to a file.
    #[serde(skip)]
    pub replay_reasoning: bool,
}

#[derive(Debug, Clone)]
pub struct ModelRequest {
    /// `"<providerId>::<modelId>"`
    pub model_ref: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub options: ModelOptions,
    /// Where the request's stable parts end, for a provider's prompt cache (context.md section 6.2). Default: nothing known.
    pub layout: RequestLayout,
}

/// What a provider that caches by markers needs to know about a request (context.md section 6.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestLayout {
    /// The byte length of the static part of `system` (block 1); the rest is the session's part (block 2). 0: one block.
    pub system_static: usize,
    /// The index in `messages` of the previous request's last message, when the history before it is the same as then.
    pub previous_end: Option<usize>,
}

impl RequestLayout {
    /// `system` split into its static part and the session's part (either may be empty).
    pub fn split_system<'a>(&self, system: &'a str) -> (&'a str, &'a str) {
        let at = self.system_static.min(system.len());
        if at == 0 || !system.is_char_boundary(at) {
            return (system, "");
        }
        system.split_at(at)
    }
}

#[derive(Debug, Clone)]
pub enum ModelDelta {
    Text(String),
    Reasoning(String),
    /// What the client is doing while no answer comes (a retry of a busy provider): shown to the owner, never part of the answer.
    Status(String),
}

#[derive(Debug, Clone, Default)]
pub struct ModelResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    pub stop_reason: Option<String>,
    /// Opaque state to store on the assistant message (see `Message::provider_state`).
    pub provider_state: Option<Value>,
    /// What the model thought, set only when the provider wants it sent back with this answer in later requests (a llama.cpp server whose
    /// chat template keeps reasoning, local-models.md section 13E.3); stored on the assistant message as `reasoning`.
    pub reasoning: Option<String>,
}

/// What a model's provider allows the loop to do with the earlier messages of a conversation (context.md section 6.6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryRules {
    /// The provider binds replayed reasoning to everything before it (Anthropic's history-editing check): the loop makes no edit of
    /// an earlier message it can avoid (no shortened old payloads, no image turned into its description).
    pub append_only: bool,
}

#[async_trait]
pub trait ModelClient: Send + Sync {
    async fn complete(
        &self,
        request: ModelRequest,
        deltas: mpsc::UnboundedSender<ModelDelta>,
        cancel: CancellationToken,
    ) -> anyhow::Result<ModelResponse>;

    /// The rules of `model_ref`'s provider for the history. Default: none (every edit of context.md section 4 is made).
    fn history_rules(&self, _model_ref: &str) -> HistoryRules {
        HistoryRules::default()
    }

    /// The window of `model_ref` when it is KNOWN: the server's own word or the owner's `contextWindow` (resources.md section 1).
    /// `None` when only a default rule says one. Default: not known.
    async fn known_window(&self, _model_ref: &str) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod source_tests {
    use super::*;
    use crate::protocol::Via;

    #[tokio::test]
    async fn the_source_is_the_turns_and_other_outside() {
        assert_eq!(current_source(), CallSource::Other);
        assert_eq!(CALL_SOURCE.scope(CallSource::of_via(Via::Task), async { current_source() }).await, CallSource::Task);
        assert_eq!(CallSource::of_via(Via::Agent).as_str(), "subagent");
        assert_eq!(CallSource::of_via(Via::Telegram), CallSource::Chat);
        assert_eq!(CallSource::of_via(Via::Voice), CallSource::Voice);
    }
}
