//! A provider's quota endpoint (usage.md section 15): the template names a **kind**, the kind is code (its host, its path, its
//! parser, its mapping into limits). Nothing here decides *when* to ask (that is the daemon's schedule); nothing here sends anything
//! but the provider's own key to the provider's own host.

pub mod openrouter;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Limit;
use crate::config::{ProviderEntry, Template};

/// The most of an answer that is read: more is refused.
pub const MAX_BODY: usize = 64 * 1024;

/// The named kind of quota endpoint a template declares. Never a URL: a kind is code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaKind {
    /// OpenRouter's `GET /api/v1/key`.
    OpenrouterKey,
}

impl QuotaKind {
    /// The name in the template and in `GET /api/usage`.
    pub fn name(self) -> &'static str {
        match self {
            QuotaKind::OpenrouterKey => "openrouter_key",
        }
    }

    /// The only host this kind may ask.
    pub fn host(self) -> &'static str {
        match self {
            QuotaKind::OpenrouterKey => "openrouter.ai",
        }
    }

    fn path(self) -> &'static str {
        match self {
            QuotaKind::OpenrouterKey => "/api/v1/key",
        }
    }

    /// What the provider is called in a sentence.
    pub fn who(self) -> &'static str {
        match self {
            QuotaKind::OpenrouterKey => "OpenRouter",
        }
    }

    /// The ids of the limits this kind owns: an answer replaces them as a set (a field that went away removes its limit).
    pub fn owned_ids(self) -> &'static [&'static str] {
        match self {
            QuotaKind::OpenrouterKey => openrouter::OWNED,
        }
    }

    /// The kind of `provider`: its template's, when it has one.
    pub fn of(provider: &ProviderEntry, templates: &[Template]) -> Option<QuotaKind> {
        templates.iter().find(|t| !provider.template_id.is_empty() && t.id == provider.template_id)?.quota
    }

    /// The address to ask: the provider's own configured origin, and only when its host is this kind's. `Err` is a sentence.
    pub fn url(self, provider: &ProviderEntry) -> Result<String, String> {
        let base = reqwest::Url::parse(provider.api.base_url.trim()).map_err(|_| "the provider's address is not a web address".to_string())?;
        if !matches!(base.scheme(), "https" | "http") || base.host_str() != Some(self.host()) {
            return Err(format!("the provider's address is not {}: it is not asked", self.host()));
        }
        let origin = base.origin().ascii_serialization();
        Ok(format!("{origin}{}", self.path()))
    }
}

/// What the key's usage says as information (credits; no limit).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyUsage {
    pub total: Option<f64>,
    pub today: Option<f64>,
    pub week: Option<f64>,
    pub month: Option<f64>,
    pub byok: Option<f64>,
}

/// One answer of a quota endpoint, mapped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quota {
    pub limits: Vec<Limit>,
    /// The key has no cap: "no limit on this key" (never 0, never 100 %).
    pub no_limit: bool,
    pub usage: Option<KeyUsage>,
    /// Fields that were refused, each as one sentence (negative, absurd, inconsistent).
    pub refused: Vec<String>,
}

/// Map an answer. `Err` is a sentence for an answer that is not the shape of the kind.
pub fn map(kind: QuotaKind, answer: &Value, now: DateTime<Utc>) -> Result<Quota, String> {
    match kind {
        QuotaKind::OpenrouterKey => openrouter::map(answer, now),
    }
}

/// The client every quota ask uses: no redirect (a key in a header must not travel to another host), a short timeout.
pub fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(std::time::Duration::from_secs(15)).connect_timeout(std::time::Duration::from_secs(10))
}

/// Ask `provider` its quota. Every `Err` is a sentence that carries no key and no body.
pub async fn fetch(http: &reqwest::Client, kind: QuotaKind, provider: &ProviderEntry, now: DateTime<Utc>) -> Result<Quota, String> {
    if !provider.enabled || provider.api_key.is_empty() {
        return Err("the provider is off or has no key: not asked".into());
    }
    let url = kind.url(provider)?;
    let mut response = http.get(url).bearer_auth(&provider.api_key).header("accept", "application/json").send().await.map_err(|e| format!("{} did not answer ({})", kind.who(), reason(&e)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => format!("{} refused the key (HTTP {})", kind.who(), status.as_u16()),
            300..=399 => format!("{} answered with a redirect (HTTP {}): not followed", kind.who(), status.as_u16()),
            n => format!("{} did not answer well (HTTP {n})", kind.who()),
        });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| format!("{} did not finish its answer ({})", kind.who(), reason(&e)))? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(format!("the answer of {} is too large: not read", kind.who()));
        }
        body.extend_from_slice(&chunk);
    }
    let answer: Value = serde_json::from_slice(&body).map_err(|_| format!("the answer of {} is not JSON", kind.who()))?;
    map(kind, &answer, now)
}

/// A reqwest error as a word, without its URL (the address is the provider's, but nothing of a request is kept).
fn reason(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "could not connect"
    } else {
        "failed"
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_openrouter;
