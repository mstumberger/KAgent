//! The model rows of the personal file and the partial model config (moved from config.rs).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{default_true, ApiType};
use crate::capabilities::{CapabilitiesPatch, Medium};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The jobs the model can take (`chat`, `live`; empty is none). A file written
    /// before S40 has no `roles`: its rows are chat models (models.md section 1).
    #[serde(default = "default_roles")]
    pub roles: Vec<String>,
    /// On: `config` holds only what the owner changed and the built-in rules give the
    /// rest. Off: the six editable fields come from `config` alone (models.md section 2).
    #[serde(default = "default_true")]
    pub smart: bool,
    #[serde(default)]
    pub config: ModelConfigPatch,
    /// This model's own API; absent: the provider's (models.md section 11).
    #[serde(default, rename = "apiType", skip_serializing_if = "Option::is_none")]
    pub api_type: Option<ApiType>,
    /// What the provider's own list said about the model (models.md section 14); written by a fetch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<ModelDetails>,
    /// What the owner set about what the model takes and makes (media.md section 1); empty: nothing set.
    #[serde(default, skip_serializing_if = "CapabilitiesPatch::is_empty")]
    pub capabilities: CapabilitiesPatch,
    /// The owner set the roles `chat` and `live` by hand: they are no longer derived from the capabilities (media.md section 1).
    #[serde(default, skip_serializing_if = "is_false")]
    pub roles_pinned: bool,
    /// Only on a row of KAgent's own router: what KAgent worked out and wrote at the last router start. A value on the row that is
    /// still equal to it is KAgent's own and is worked out again at the next start; a value that differs is the owner's and is kept
    /// (local-models.md section 13C.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_wrote: Option<RouterWrote>,
    /// The tags the server's list gives the model (models.md section 14.0), written by a fetch. Shown only: nothing may depend on one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// What KAgent wrote on a router row: the roles, whether the row reads images, whether it takes a JSON schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterWrote {
    pub roles: Vec<String>,
    pub supports_image: bool,
    pub supports_json_schema: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// The kind, and the role, of a decision model: it answers typed questions and never chats (decision.md).
pub const DECISION: &str = "decision";

/// What a provider's model list says about a model (models.md section 14). Prices are USD per million tokens,
/// absent when the list gives none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelDetails {
    /// `chat`, `embedding`, or another type of the list (`decision`, `image`, `video`, `realtime`, `transcription`, `other`).
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_api: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    #[serde(default)]
    pub image: bool,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub reasoning: bool,
    /// The kinds the list says the model takes and makes (`modalities` of OpenCode, `architecture` of OpenRouter); empty: the list says nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Medium>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Medium>,
    /// USD per image, when the list gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_price: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_price: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_price: Option<f64>,
    /// Both prices are 0.
    #[serde(default)]
    pub free: bool,
    /// A free model that answers only inside its vendor's own client (OpenCode): not selectable until `free_answered`.
    #[serde(default)]
    pub gated: bool,
    /// The result of a "Test" with the owner's key on a gated model: `true` it answered 200, `false` it was refused (403).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_answered: Option<bool>,
}

impl ModelDetails {
    /// The fields of a model's config the list says (models.md section 14): a layer between the built-in rules and the owner's patch.
    /// Reasoning levels only where "enabled" and "disabled" have a meaning in the request (Anthropic and Gemini).
    pub fn patch(&self, api: ApiType) -> ModelConfigPatch {
        let levels = (self.reasoning && matches!(api, ApiType::AnthropicMessages | ApiType::GeminiGenerateContent)).then(|| vec!["disabled".to_string(), "enabled".to_string()]);
        ModelConfigPatch {
            context_window: self.context_window.filter(|n| *n > 0),
            max_output_tokens: self.max_output_tokens.filter(|n| *n > 0),
            supports_tool_call: Some(self.tools),
            supports_image: Some(self.image),
            reasoning_levels: levels,
            ..Default::default()
        }
    }

    /// A decision model KAgent can ask: one that a llama.cpp server listed (decision.md section 2). A list that names an API of its own
    /// for it (OpenCode's `systemone` family) is another address and is not used.
    pub fn decides(&self) -> bool {
        self.kind == DECISION && self.recommended_api.is_none()
    }

    /// A free model that answers only inside its vendor's client, and has not answered this owner's key.
    pub fn locked(&self) -> bool {
        self.gated && self.free_answered != Some(true)
    }
}

fn default_roles() -> Vec<String> {
    vec!["chat".into()]
}

/// Partial model config; layers overlay each other (every field optional).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelConfigPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_tool_call: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_image: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_levels: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_patches: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_live: Option<bool>,
    /// The model answers to a JSON schema as `response_format` (OpenAI-compatible); Ollama's `format` needs no flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_json_schema: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_protocol: Option<String>,
    /// Send the model's earlier reasoning back as `reasoning_content` (chat completions); a llama.cpp server whose template keeps reasoning says so
    /// itself (local-models.md section 13E.3). Off for every other provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_patch: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
}

impl ModelConfigPatch {
    /// `true` while nothing is set.
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none()
            && self.context_window.is_none()
            && self.max_output_tokens.is_none()
            && self.supports_tool_call.is_none()
            && self.supports_image.is_none()
            && self.reasoning_levels.is_none()
            && self.reasoning_patches.is_none()
            && self.supports_live.is_none()
            && self.supports_json_schema.is_none()
            && self.live_protocol.is_none()
            && self.replay_reasoning.is_none()
            && self.request_patch.is_none()
            && self.roles.is_none()
    }

    /// `self` overlaid by `over`: `over`'s present fields win.
    pub fn overlay(&self, over: &Self) -> Self {
        Self {
            enabled: over.enabled.or(self.enabled),
            context_window: over.context_window.or(self.context_window),
            max_output_tokens: over.max_output_tokens.or(self.max_output_tokens),
            supports_tool_call: over.supports_tool_call.or(self.supports_tool_call),
            supports_image: over.supports_image.or(self.supports_image),
            reasoning_levels: over.reasoning_levels.clone().or_else(|| self.reasoning_levels.clone()),
            reasoning_patches: over.reasoning_patches.clone().or_else(|| self.reasoning_patches.clone()),
            supports_live: over.supports_live.or(self.supports_live),
            supports_json_schema: over.supports_json_schema.or(self.supports_json_schema),
            live_protocol: over.live_protocol.clone().or_else(|| self.live_protocol.clone()),
            replay_reasoning: over.replay_reasoning.or(self.replay_reasoning),
            request_patch: over.request_patch.clone().or_else(|| self.request_patch.clone()),
            roles: over.roles.clone().or_else(|| self.roles.clone()),
        }
    }
}
