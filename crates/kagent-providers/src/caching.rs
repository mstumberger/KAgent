//! How a provider's prompt cache is used (context.md section 6.1, config.md section 4): `caching` of a provider, and its default.

use serde::{Deserialize, Serialize};

use crate::config::ProviderEntry;

/// `caching` of a provider (config.md section 4, context.md section 6.1). An unknown value fails the load of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Caching {
    /// KAgent sends `cache_control` markers (Anthropic's own API).
    Anthropic,
    /// KAgent sends nothing: the provider caches by itself, or not at all.
    Auto,
    /// KAgent sends nothing, and says so.
    Off,
}

impl ProviderEntry {
    /// The provider's `caching`, else `anthropic` for Anthropic's own API (the `anthropic` template, or the host
    /// `api.anthropic.com`) and `auto` for every other provider: a gateway is never sent a field it did not ask for.
    pub fn caching(&self) -> Caching {
        if let Some(c) = self.caching {
            return c;
        }
        if self.is_anthropic_api() {
            Caching::Anthropic
        } else {
            Caching::Auto
        }
    }

    /// Anthropic's own API: the `anthropic` template, or the host `api.anthropic.com`. Its rules for replayed reasoning
    /// (context.md section 6.6) hold here and nowhere else: DeepSeek's endpoint and gateways speak the same shape with their own rules.
    pub fn is_anthropic_api(&self) -> bool {
        let host = reqwest::Url::parse(&self.api.base_url).ok().and_then(|u| u.host_str().map(str::to_string));
        self.template_id == "anthropic" || host.as_deref() == Some("api.anthropic.com")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ApiConfig;

    fn provider(template: &str, base: &str, caching: Option<Caching>) -> ProviderEntry {
        ProviderEntry { id: "p".into(), name: "P".into(), template_id: template.into(), enabled: true, api: ApiConfig { base_url: base.into(), ..Default::default() }, api_key: String::new(), api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new(), caching, machine: None }
    }

    #[test]
    fn only_anthropics_own_api_gets_markers_by_default() {
        assert_eq!(provider("anthropic", "https://api.anthropic.com/v1", None).caching(), Caching::Anthropic, "the template");
        assert_eq!(provider("", "https://api.anthropic.com", None).caching(), Caching::Anthropic, "the host, added by hand");
        assert_eq!(provider("deepseek", "https://api.deepseek.com/anthropic", None).caching(), Caching::Auto, "the anthropic shape of another provider");
        assert_eq!(provider("", "https://gateway.example/anthropic", None).caching(), Caching::Auto, "a gateway is never sent a field it did not ask for");
        assert_eq!(provider("", "https://api.anthropic.com.evil.example", None).caching(), Caching::Auto, "the host itself, not a prefix");
        assert_eq!(provider("anthropic", "https://api.anthropic.com/v1", Some(Caching::Off)).caching(), Caching::Off, "the owner's value wins");
        assert_eq!(provider("deepseek", "https://api.deepseek.com/anthropic", Some(Caching::Anthropic)).caching(), Caching::Anthropic);
    }

    #[test]
    fn anthropics_own_api_is_the_template_or_the_host_and_not_the_owners_caching() {
        assert!(provider("anthropic", "https://api.anthropic.com/v1", Some(Caching::Off)).is_anthropic_api(), "caching off changes nothing of the reasoning rules");
        assert!(provider("", "https://api.anthropic.com", None).is_anthropic_api());
        assert!(!provider("deepseek", "https://api.deepseek.com/anthropic", Some(Caching::Anthropic)).is_anthropic_api());
        assert!(!provider("", "https://api.anthropic.com.evil.example", None).is_anthropic_api());
    }

    #[test]
    fn the_field_is_lowercase_left_out_when_unset_and_an_unknown_value_fails() {
        let p = provider("", "http://x", Some(Caching::Auto));
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["caching"], "auto");
        assert!(serde_json::to_value(provider("", "http://x", None)).unwrap().get("caching").is_none());
        let mut bad = v.clone();
        bad["caching"] = serde_json::json!("always");
        assert!(serde_json::from_value::<ProviderEntry>(bad).is_err(), "a typo fails loudly");
        let back: ProviderEntry = serde_json::from_value(v).unwrap();
        assert_eq!(back.caching, Some(Caching::Auto));
    }
}
