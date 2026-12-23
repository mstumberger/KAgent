//! Provider config types (docs/specs/config.md sections 3-4): the same API types,
//! template/provider/model split and layering order ZCode uses.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capabilities::{CapabilitiesPatch, Medium};
pub use crate::caching::Caching;

/// The three provider API shapes KAgent speaks (same names as ZCode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ApiType {
    #[serde(rename = "anthropic-messages")]
    AnthropicMessages,
    #[default]
    #[serde(rename = "openai-chat-completions")]
    OpenaiChatCompletions,
    #[serde(rename = "openai-responses")]
    OpenaiResponses,
    /// Ollama /api/chat: honours num_ctx (the OpenAI endpoint silently does not).
    #[serde(rename = "ollama-native")]
    OllamaNative,
    /// Gemini `generateContent` (models.md section 12).
    #[serde(rename = "gemini-generate-content")]
    GeminiGenerateContent,
}

impl ApiType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AnthropicMessages => "anthropic-messages",
            Self::OpenaiChatCompletions => "openai-chat-completions",
            Self::OllamaNative => "ollama-native",
            Self::OpenaiResponses => "openai-responses",
            Self::GeminiGenerateContent => "gemini-generate-content",
        }
    }
}

/// How a provider's paths are laid out (models.md section 15). `opencode`: one base, a family of paths under it
/// (`/openai/v1`, `/anthropic`, `/google/v1beta`), the model's own API type choosing the family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Routing {
    #[serde(rename = "opencode")]
    Opencode,
}

/// How the key travels (models.md section 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Auth {
    #[serde(rename = "bearer")]
    Bearer,
    #[serde(rename = "x-api-key")]
    XApiKey,
    #[serde(rename = "x-goog-api-key")]
    XGoogApiKey,
}

impl Auth {
    /// The provider's setting, else by API type and address: Google's own host takes `x-goog-api-key`, the Anthropic format
    /// `x-api-key`, everything else (a gateway included) a bearer token.
    pub fn of(api: &ApiConfig, api_type: ApiType) -> Self {
        if let Some(a) = api.auth {
            return a;
        }
        let google = reqwest::Url::parse(&api.base_url).ok().and_then(|u| u.host_str().map(|h| h == "generativelanguage.googleapis.com")).unwrap_or(false);
        match api_type {
            ApiType::GeminiGenerateContent if google => Self::XGoogApiKey,
            ApiType::AnthropicMessages => Self::XApiKey,
            _ => Self::Bearer,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApiConfig {
    #[serde(rename = "type", default = "default_api_type")]
    pub api_type: ApiType,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// How the key travels; absent: by API type and address (`Auth::of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    /// The layout of the paths under the base; absent: the base is the API's own (`routing.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<Routing>,
}

fn default_api_type() -> ApiType {
    ApiType::OpenaiChatCompletions
}

/// "Add provider" picker entry, generated from ZCode's templates (plus extras).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub api: ApiConfig,
    #[serde(default)]
    pub key_url: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub live_models: Vec<String>,
    #[serde(default)]
    pub voices: Vec<String>,
    /// The kind of quota endpoint this provider has (usage.md section 15.1): a name, never a URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<crate::usage::quota::QuotaKind>,
    /// What a call of a media model costs, by model id (media.md section 8.1): only `gemini` fills it, from documentation (section 9.7).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub media_prices: BTreeMap<String, crate::price::Price>,
    /// What a chat model's tokens cost, by model id (spend.md section 1): from the provider's documentation, marked so where it is filled.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub token_prices: BTreeMap<String, crate::price::TokenPrice>,
}

/// A user-added provider (providers.json).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub template_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub api: ApiConfig,
    #[serde(default)]
    pub api_key: String,
    /// `secret-service` when the key lives in the desktop keyring (KWallet / GNOME
    /// Keyring) instead of this file. The in-memory entry still holds the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub models: Vec<ModelEntry>,
    #[serde(default)]
    pub models_fetched_at: Option<String>,
    #[serde(default)]
    pub last_error: String,
    /// How the provider's prompt cache is used (context.md section 6.1); absent: by the provider (`ProviderEntry::caching`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caching: Option<Caching>,
    /// Whose machine the provider runs on, when it is not decided by its address (`chooser.md` section 2): `kagent` is KAgent's
    /// own llama.cpp router (set by the daemon only), `own` the owner's tick "This is my own machine" on a router at another address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
}

/// See `ProviderEntry::machine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Machine {
    Kagent,
    Own,
}

fn default_true() -> bool {
    true
}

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

/// The generated builtin catalog shipped with the daemon.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct BuiltinCatalog {
    #[serde(default)]
    pub templates: Vec<Template>,
    #[serde(default, rename = "modelRules")]
    pub model_rules: Vec<ModelRule>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelRule {
    #[serde(rename = "match")]
    pub match_: RuleMatch,
    pub config: ModelConfigPatch,
    /// A default for what no rule that names the model says: it fills a field only when no rule with a model name of its own set that
    /// field (a local proxy on 127.0.0.1 serving `glm-5` keeps the limits of `glm-5`). Applied in its class, so rules after it still win.
    #[serde(default, rename = "lastResort")]
    pub last_resort: bool,
}

// deny_unknown_fields: a misspelled match key must fail loudly at load time instead of
// silently turning a scoped rule into a global one.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleMatch {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub api_type: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub template_id: Option<String>,
}

/// The on-disk personal file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersFile {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderEntry>,
    /// The named keys of each provider (routes.md section 4); omitted when there are none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub credentials: BTreeMap<String, Vec<Credential>>,
}

/// A key a provider holds besides its own, with a name (routes.md section 4). The key lives in the keyring like a provider's.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    pub name: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_ref: Option<String>,
}

/// Never prints the key: a credential in a log line or a failed assertion shows its name only.
impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential").field("name", &self.name).field("has_key", &!self.api_key.is_empty()).finish()
    }
}

/// Mask an API key for display: `****` when short, else `abc...wxyz`.
pub fn mask_key(key: &str) -> String {
    if key.len() < 12 {
        "****".into()
    } else {
        format!("{}...{}", &key[..3], &key[key.len() - 4..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masking() {
        assert_eq!(mask_key("sk-ant-abcdefghijkl1234"), "sk-...1234");
        assert_eq!(mask_key("short"), "****");
        assert_eq!(mask_key(""), "****");
    }

    #[test]
    fn overlay_precedence() {
        let base = ModelConfigPatch {
            context_window: Some(100_000),
            reasoning_levels: Some(vec!["low".into()]),
            ..Default::default()
        };
        let over = ModelConfigPatch { context_window: Some(50_000), ..Default::default() };
        let merged = base.overlay(&over);
        assert_eq!(merged.context_window, Some(50_000));
        assert_eq!(merged.reasoning_levels, Some(vec!["low".into()]));
    }

    #[test]
    fn entry_defaults_of_a_file_written_before_s40() {
        let e: ModelEntry = serde_json::from_str(r#"{"id": "m"}"#).unwrap();
        assert!(e.enabled && e.smart, "smart is the default, also for an old file");
        assert_eq!(e.roles, vec!["chat".to_string()], "a row without roles is a chat model");
        // An empty list is no job, and a manual model is written as such.
        let e: ModelEntry = serde_json::from_str(r#"{"id": "m", "roles": [], "smart": false}"#).unwrap();
        assert!(e.roles.is_empty());
        assert!(!e.smart);
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"id":"m","name":"","enabled":true,"roles":[],"smart":false,"config":{}}"#);
    }

    #[test]
    fn a_row_of_a_v2_file_loads_unchanged_and_is_written_without_the_new_fields() {
        let raw = r#"{"id":"m","name":"","enabled":true,"roles":["chat"],"smart":true,"config":{}}"#;
        let e: ModelEntry = serde_json::from_str(raw).unwrap();
        assert_eq!((e.api_type, e.details.is_none()), (None, true));
        assert_eq!(serde_json::to_string(&e).unwrap(), raw);
        let e: ModelEntry = serde_json::from_str(r#"{"id":"m","apiType":"openai-responses"}"#).unwrap();
        assert_eq!(e.api_type, Some(ApiType::OpenaiResponses));
        assert!(serde_json::to_string(&e).unwrap().contains(r#""apiType":"openai-responses""#));
    }

    #[test]
    fn parses_generated_catalog() {
        let raw = include_str!("../../../config/providers.builtin.json");
        let cat: BuiltinCatalog = serde_json::from_str(raw).expect("generated catalog parses");
        assert!(cat.templates.len() >= 20, "need >= 20 templates, got {}", cat.templates.len());
        for id in ["anthropic", "openai", "ollama", "gemini"] {
            assert!(cat.templates.iter().any(|t| t.id == id), "missing template {id}");
        }
        assert!(cat.templates.iter().any(|t| t.api.api_type == ApiType::AnthropicMessages));
        assert!(!cat.model_rules.is_empty());
        // The Claude prices (spend.md section 1; from documentation, not recorded) and no price in any other template.
        let anthropic = cat.templates.iter().find(|t| t.id == "anthropic").unwrap();
        let fable = &anthropic.token_prices["claude-fable-5-2"];
        assert_eq!((fable.input, fable.output, fable.cache_read, fable.cache_write, fable.currency.as_str()), (8_000_000, 40_000_000, Some(200_000), Some(10_000_000), "USD"));
        assert_eq!(anthropic.token_prices.len(), 4);
        assert!(cat.templates.iter().filter(|t| t.id != "anthropic").all(|t| t.token_prices.is_empty()));
    }
}
