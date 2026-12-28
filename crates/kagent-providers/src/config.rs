//! Provider config types (docs/specs/config.md sections 3-4): the same API types,
//! template/provider/model split and layering order ZCode uses.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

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

mod model;
pub use model::{ModelConfigPatch, ModelDetails, ModelEntry, RouterWrote, DECISION};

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
mod tests;
