//! The price of a chat model's tokens (spend.md section 1): the owner's (`capabilities.tokenPrice`), else what the provider's own list
//! said (USD per million tokens, input and output only), else the template's `tokenPrices`. A model on this machine or network that has no
//! price of the owner's costs nothing. Anything else has no price: never 0.

use serde::Serialize;

use super::{split_account, split_ref, ProviderStore};
use crate::config::{ModelEntry, ProviderEntry};
use crate::price::TokenPrice;

/// Where a price came from, as the Models page says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PriceSource {
    Owner,
    List,
    Template,
}

/// What a model costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelPrice {
    /// A local provider with no price of the owner's: nothing is paid.
    Local,
    Priced { price: TokenPrice, source: PriceSource },
    /// No price is known: the cost of a request is unknown (never 0).
    Unpriced,
}

impl ProviderStore {
    /// The price of `model_ref` (`<providerId>[#<credential>]::<modelId>`); a ref that names no model has none.
    pub fn token_price(&self, model_ref: &str) -> ModelPrice {
        let Some((part, mid)) = split_ref(model_ref) else { return ModelPrice::Unpriced };
        let pid = split_account(part).0;
        let file = self.file.read().unwrap();
        let Some(provider) = file.providers.get(pid) else { return ModelPrice::Unpriced };
        match provider.models.iter().find(|m| m.id == mid) {
            Some(model) => self.price_of(provider, model),
            None => ModelPrice::Unpriced,
        }
    }

    /// The price of one row of a provider.
    pub fn price_of(&self, provider: &ProviderEntry, model: &ModelEntry) -> ModelPrice {
        if let Some(price) = &model.capabilities.token_price {
            return ModelPrice::Priced { price: price.clone(), source: PriceSource::Owner };
        }
        if crate::local::is_local(provider) {
            return ModelPrice::Local;
        }
        if let Some(price) = model.details.as_ref().and_then(|d| TokenPrice::of_list(d.input_price, d.output_price)) {
            return ModelPrice::Priced { price, source: PriceSource::List };
        }
        let template = self.templates().iter().find(|t| t.id == provider.template_id);
        match template.and_then(|t| t.token_prices.get(&model.id)) {
            Some(price) => ModelPrice::Priced { price: price.clone(), source: PriceSource::Template },
            None => ModelPrice::Unpriced,
        }
    }

    /// The price as the Models page shows it on a row: `{price, source}`, `{local: true}` or null.
    pub fn price_view(&self, provider: &ProviderEntry, model: &ModelEntry) -> serde_json::Value {
        match self.price_of(provider, model) {
            ModelPrice::Local => serde_json::json!({"local": true}),
            ModelPrice::Priced { price, source } => serde_json::json!({"price": price, "source": source}),
            ModelPrice::Unpriced => serde_json::Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ApiConfig, BuiltinCatalog, ModelDetails, Template};

    fn store(dir: &std::path::Path) -> ProviderStore {
        let mut template = Template { id: "anthropic".into(), name: "Anthropic".into(), ..Default::default() };
        template.token_prices.insert("claude-x".into(), TokenPrice::new("8", "40", Some("0.20"), Some("10"), "USD").unwrap());
        let s = ProviderStore::load(dir.join("providers.json"), BuiltinCatalog { templates: vec![template], model_rules: vec![] }, &[]).unwrap();
        let row = |id: &str| ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() };
        let entry = |id: &str, template: &str, url: &str, models: Vec<ModelEntry>| ProviderEntry { id: id.into(), name: id.into(), template_id: template.into(), enabled: true, api: ApiConfig { base_url: url.into(), ..Default::default() }, api_key: "k".into(), api_key_ref: None, models, models_fetched_at: None, last_error: String::new(), caching: None, machine: None };
        let mut listed = row("listed");
        listed.details = Some(ModelDetails { kind: "chat".into(), input_price: Some(3.0), output_price: Some(15.0), ..Default::default() });
        let mut owned = row("claude-x");
        owned.capabilities.token_price = Some(TokenPrice::new("1", "2", None, None, "EUR").unwrap());
        {
            let mut f = s.file.write().unwrap();
            f.providers.insert("a".into(), entry("a", "anthropic", "https://api.anthropic.com", vec![row("claude-x"), row("claude-y"), listed]));
            f.providers.insert("mine".into(), entry("mine", "anthropic", "https://api.anthropic.com", vec![owned]));
            f.providers.insert("ollama".into(), entry("ollama", "ollama", "http://127.0.0.1:11434", vec![row("qwen")]));
        }
        s
    }

    #[test]
    fn the_owner_then_the_list_then_the_template_and_nothing_is_never_zero() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        let priced = |r: &str| match s.token_price(r) {
            ModelPrice::Priced { price, source } => Some((price.input, price.currency, source)),
            _ => None,
        };
        assert_eq!(priced("a::claude-x"), Some((8_000_000, "USD".into(), PriceSource::Template)));
        assert_eq!(priced("a#work::claude-x"), Some((8_000_000, "USD".into(), PriceSource::Template)), "a named credential is the same model");
        assert_eq!(priced("a::listed"), Some((3_000_000, "USD".into(), PriceSource::List)));
        assert_eq!(priced("mine::claude-x"), Some((1_000_000, "EUR".into(), PriceSource::Owner)), "the owner's price wins over the template's");
        assert_eq!(s.token_price("a::claude-y"), ModelPrice::Unpriced, "a model the template does not price has none");
        assert_eq!(s.token_price("ollama::qwen"), ModelPrice::Local);
        for nothing in ["a::nope", "nope::claude-x", "route::fast", "garbage"] {
            assert_eq!(s.token_price(nothing), ModelPrice::Unpriced, "{nothing}");
        }
    }
}
