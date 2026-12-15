//! What a provider's own model list says (models.md sections 14 to 16): OpenCode's and OpenRouter's lists carry limits, input
//! kinds, tools, reasoning, prices and, for OpenCode, the API each model is called through. Other providers give ids only.

mod opencode;
mod openrouter;

use serde_json::Value;

use crate::config::{ApiConfig, ApiType, ModelDetails, Routing};

/// One model of a fetched list.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub id: String,
    /// The API the list says to call it through, when the provider routes by model.
    pub api_type: Option<ApiType>,
    pub details: Option<ModelDetails>,
}

impl From<&str> for Fetched {
    fn from(id: &str) -> Self {
        Self::id(id)
    }
}

impl Fetched {
    pub fn id(id: impl Into<String>) -> Self {
        Self { id: id.into(), api_type: None, details: None }
    }

    /// The jobs the list gives the row: `chat` for a chat model that can be called, none for the rest.
    pub fn roles(&self) -> Option<Vec<String>> {
        let d = self.details.as_ref()?;
        Some(if d.kind == "chat" { vec!["chat".into()] } else { Vec::new() })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Plain,
    Opencode,
    Openrouter,
}

/// Which list a provider answers: by its routing, or by its host.
pub fn source_of(api: &ApiConfig) -> Source {
    if api.routing == Some(Routing::Opencode) {
        return Source::Opencode;
    }
    let host = reqwest::Url::parse(&api.base_url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    if host == "openrouter.ai" {
        Source::Openrouter
    } else {
        Source::Plain
    }
}

/// The models of an answer to the list request.
pub fn parse(source: Source, body: &Value) -> Vec<Fetched> {
    match source {
        Source::Opencode => opencode::parse(body),
        Source::Openrouter => openrouter::parse(body),
        Source::Plain => crate::discovery::ids_of(body).into_iter().map(Fetched::id).collect(),
    }
}

/// USD per million tokens from a price that may be a number or a string of dollars per token.
pub(crate) fn per_million(v: Option<&Value>, per_token: bool) -> Option<f64> {
    let n = match v? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some(if per_token { n * 1_000_000.0 } else { n })
}
