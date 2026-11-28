//! A key's credit as a limit (usage.md section 10): OpenRouter's `GET /api/v1/key`. The caller decides when to ask (at most every ten
//! minutes, and after a 402 or 429); nothing here sends anything but the key to the provider it belongs to.

use serde_json::Value;

use super::{Limit, Source, Unit};
use crate::config::ProviderEntry;
use crate::listing::Source as ListSource;

/// Whether `provider` is OpenRouter: the one provider whose key has a credit endpoint.
pub fn has_credit(provider: &ProviderEntry) -> bool {
    crate::listing::source_of(&provider.api) == ListSource::Openrouter
}

/// `GET <base>/v1/key` of OpenRouter (the base is `https://openrouter.ai/api`, with or without `/v1`).
pub fn url(provider: &ProviderEntry) -> String {
    format!("{}/v1/key", provider.api.base_url.trim_end_matches('/').trim_end_matches("/v1"))
}

fn cents(v: &Value) -> Option<u64> {
    let dollars = v.as_f64().filter(|d| d.is_finite() && *d >= 0.0)?;
    Some((dollars * 100.0).round() as u64)
}

/// The limit of an answer: only a key with a cap above zero and a remainder between 0 and the cap has one. A key with no cap
/// (`limit` null), or numbers that do not fit, gives none: never an invented limit.
pub fn limit_of(answer: &Value) -> Option<Limit> {
    let data = answer.get("data")?;
    let total = cents(data.get("limit")?)?;
    let left = cents(data.get("limit_remaining")?)?;
    (total > 0 && left <= total).then(|| Limit::new("credit", "Credit", Some(total - left), Some(total), Unit::Usd, None, Source::Provider))
}

/// Ask for the key's credit. `Ok(None)`: the key has no cap.
pub async fn fetch(http: &reqwest::Client, provider: &ProviderEntry) -> anyhow::Result<Option<Limit>> {
    anyhow::ensure!(has_credit(provider) && !provider.api_key.is_empty(), "no key to ask for");
    let response = http.get(url(provider)).bearer_auth(&provider.api_key).send().await.map_err(|e| anyhow::anyhow!("request failed: {e:#}"))?;
    anyhow::ensure!(response.status().is_success(), "the credit of the key: HTTP {}", response.status());
    let answer: Value = response.json().await.map_err(|e| anyhow::anyhow!("the credit of the key: {e:#}"))?;
    Ok(limit_of(&answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Level;
    use serde_json::json;

    // FIXTURES: from OpenRouter's documentation (`GET /api/v1/key`), not recorded: the endpoint needs a key and none was used.
    fn answer(limit: Value, remaining: Value) -> Value {
        json!({"data": {"label": "sk-or-v1-abc...xyz", "limit": limit, "usage": 0.37, "limit_remaining": remaining, "is_free_tier": false, "rate_limit": {"requests": 10, "interval": "10s"}}})
    }

    #[test]
    fn a_capped_key_is_a_limit_in_cents() {
        let l = limit_of(&answer(json!(10.0), json!(9.63))).unwrap();
        assert_eq!((l.id.as_str(), l.name.as_str(), l.unit, l.used, l.total, l.level), ("credit", "Credit", Unit::Usd, Some(37), Some(1000), Level::Fine));
        assert_eq!(l.source, Source::Provider);
        assert!(l.resets_at.is_none());
        assert_eq!(limit_of(&answer(json!(10), json!(0.5))).unwrap().level, Level::NearlyOut);
        assert_eq!(limit_of(&answer(json!(10), json!(0))).unwrap().level, Level::Out, "spent to the cent");
    }

    #[test]
    fn what_is_no_cap_or_does_not_fit_is_no_limit() {
        for (limit, remaining) in [(json!(null), json!(null)), (json!(0), json!(0)), (json!(10), json!(11)), (json!(10), json!(-1)), (json!(10), json!(null)), (json!("10"), json!("5")), (json!(-5), json!(1))] {
            assert!(limit_of(&answer(limit.clone(), remaining.clone())).is_none(), "{limit} {remaining}");
        }
        assert!(limit_of(&json!({"error": {"code": 401}})).is_none());
    }

    #[test]
    fn only_openrouter_has_a_credit_and_its_address() {
        let mut p = ProviderEntry { id: "openrouter".into(), name: "OpenRouter".into(), template_id: "openrouter".into(), enabled: true, api: crate::config::ApiConfig { base_url: "https://openrouter.ai/api".into(), ..Default::default() }, api_key: "k".into(), api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new() };
        assert!(has_credit(&p));
        assert_eq!(url(&p), "https://openrouter.ai/api/v1/key");
        p.api.base_url = "https://openrouter.ai/api/v1/".into();
        assert_eq!(url(&p), "https://openrouter.ai/api/v1/key");
        p.api.base_url = "https://opencode.ai/inference".into();
        assert!(!has_credit(&p));
    }

    #[tokio::test]
    async fn fetch_asks_the_provider_itself_with_the_key_as_a_bearer() {
        let body = serde_json::to_string(&answer(json!(10.0), json!(9.63))).unwrap();
        let (base, hits, seen) = crate::client::tests::serve_seen(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
        // The test server stands in for openrouter.ai: only the address differs, so `has_credit` is checked on the real one above.
        let p = ProviderEntry { id: "x".into(), name: "x".into(), template_id: String::new(), enabled: true, api: crate::config::ApiConfig { base_url: "https://openrouter.ai/api".into(), ..Default::default() }, api_key: "sekret".into(), api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new() };
        let http = reqwest::Client::builder().resolve("openrouter.ai", base.trim_start_matches("http://").trim_end_matches("/v1").parse().unwrap()).build().unwrap();
        let got = fetch(&http, &ProviderEntry { api: crate::config::ApiConfig { base_url: "http://openrouter.ai/api".into(), ..p.api.clone() }, ..p.clone() }).await;
        // The scheme is http for the stand-in; the listing source is decided by the host.
        let limit = got.unwrap().unwrap();
        assert_eq!(limit.used, Some(37));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let req = seen.lock().unwrap()[0].to_lowercase();
        assert!(req.starts_with("get /api/v1/key ") && req.contains("authorization: bearer sekret"), "{req}");
        let none = ProviderEntry { api_key: String::new(), ..p };
        assert!(fetch(&http, &none).await.is_err(), "no key, no request");
    }
}
