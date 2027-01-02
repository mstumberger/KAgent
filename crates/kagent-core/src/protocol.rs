//! Provider-neutral conversation types and the event stream the UI consumes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

/// Where a message came from. Voice transcripts are kept in the same history so the
/// text agent and the live model share one conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    #[default]
    Text,
    Voice,
    /// A scheduled task's prompt (session origin `task`).
    Task,
    /// A Telegram chat message (S29).
    Telegram,
    /// To or from a subagent (S31).
    Agent,
    /// A message of the screen watch: its hit, its end (screen-watch.md section 3).
    Watch,
    /// A note of the daemon into a running turn (agent-loop.md C): stored as a message of role user, never the owner's words.
    Note,
}

/// The pixels of an image while a request is built (`agent/vision.rs`): never stored in the
/// session file and never sent to the UI.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Pixels(pub std::sync::Arc<Vec<u8>>);

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pixels({} bytes)", self.0.len())
    }
}

/// An image of a message (vision.md section 1). The pixels are a file beside the session
/// (`session/images.rs`); this is the reference to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageRef {
    pub id: String,
    /// `image/png` or `image/jpeg`: what the store kept after re-encoding.
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// What the vision model said the image shows (vision.md section 2), made once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The model that wrote `description`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_by: Option<String>,
    /// Set on the copy that goes into one model request.
    #[serde(skip)]
    pub data: Option<Pixels>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub role: Role,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_error: bool,
    #[serde(default, skip_serializing_if = "is_text")]
    pub via: Via,
    /// Opaque provider data that must be replayed verbatim (e.g. Anthropic thinking
    /// signatures). Never shown to the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_state: Option<Value>,
    /// What the model thought before this answer, kept only for a server that wants it sent back as `reasoning_content` (local-models.md
    /// section 13E.3). Counted as reasoning in every estimate. Old files have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// The images of a user message, at most 4 (vision.md section 1); empty is left out of the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRef>,
    /// A flow the owner edited (diagrams.md section 13.7): for the page, which draws it; never sent to a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram_edit: Option<Box<DiagramEdit>>,
}

/// What the page draws of the message of an edited diagram: which one it was, the changes and the edited drawing as the store
/// holds one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagramEdit {
    /// `<session>/<n>` of the original.
    pub of: String,
    pub changes: Vec<crate::diagram::Change>,
    pub diagram: Value,
}

fn is_false(v: &bool) -> bool {
    !*v
}
fn is_zero(v: &u64) -> bool {
    *v == 0
}
fn is_text(v: &Via) -> bool {
    *v == Via::Text
}

impl Message {
    /// A message of the owner or of a caller that stands in for them: it starts a turn. A note of the daemon does not
    /// (compaction cuts and the hint of the tool budget look for these).
    pub fn is_user_turn(&self) -> bool {
        self.role == Role::User && self.via != Via::Note
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::base(Role::User, content.into())
    }
    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self { tool_calls, ..Self::base(Role::Assistant, content.into()) }
    }
    pub fn tool_result(call: &ToolCall, content: impl Into<String>, is_error: bool) -> Self {
        Self {
            tool_call_id: Some(call.id.clone()),
            tool_name: Some(call.name.clone()),
            is_error,
            ..Self::base(Role::Tool, content.into())
        }
    }
    pub fn with_images(mut self, images: Vec<ImageRef>) -> Self {
        self.images = images;
        self
    }
    pub fn with_diagram_edit(mut self, edit: Option<Box<DiagramEdit>>) -> Self {
        self.diagram_edit = edit;
        self
    }
    pub fn with_via(mut self, via: Via) -> Self {
        self.via = via;
        self
    }
    fn base(role: Role, content: String) -> Self {
        Self {
            role,
            content,
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            is_error: false,
            via: Via::Text,
            provider_state: None,
            reasoning: None,
            images: Vec::new(),
            diagram_edit: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolCallStatus {
    Ok,
    Error,
    Denied,
    Cancelled,
    Skipped,
    /// Nothing changed; the result says what to do instead (agent-loop.md B.1).
    NotDone,
    /// Only shown to the owner; nothing was changed.
    Shown,
    /// Part of the job is done.
    Partial,
    /// Whether the effect exists is not known: looked up before a repeat (agent-loop.md B.4).
    UnknownOutcome,
    /// A read that stopped part way: never "none found".
    Incomplete,
}

impl ToolCallStatus {
    /// Does the model read the result as a failure (`is_error` of its tool result)? `Shown`, `Partial` and `Incomplete` are information.
    pub fn is_failure(self) -> bool {
        !matches!(self, Self::Ok | Self::Shown | Self::Partial | Self::Incomplete)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// The whole prompt, its cached part included (context.md section 4.1).
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// The part of `input_tokens` the provider read from its prompt cache; 0 when it does not say.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_read_tokens: u64,
    /// The part of `input_tokens` the provider wrote to its prompt cache (`cache_creation_input_tokens`); 0 when it does not say
    /// (context.md section 6.4).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_write_tokens: u64,
    /// The part of `output_tokens` spent on reasoning; 0 when it does not say.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reasoning_tokens: u64,
    /// What the answer says it cost, in US dollars (`usage.cost` of OpenCode and OpenRouter); never an estimate (usage.md section 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// Where the provider billed it (`usage.opencode.billing_source`: an allowance, a balance), when the answer says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_source: Option<String>,
    /// What a plan's allowance had in USD after this answer, when it says both the total and what is left (`usage.opencode.allowance`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<Allowance>,
}

/// A plan's allowance in US dollars.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Allowance {
    pub total: f64,
    pub left: f64,
}

/// The button of a notice: the window posts `body` to `path` (an `/api/...` route of the daemon).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeAction {
    pub label: String,
    pub path: String,
    pub body: serde_json::Value,
}

mod event;
pub use event::AgentEvent;
