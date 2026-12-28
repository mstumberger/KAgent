//! The daemon's guard with the real providers' store and counters: prices from the template (from documentation, not recorded), the
//! owner's and the local model's; the cost of a request with cache parts; unknown is not 0; the day and the conversation it adds to.

use std::sync::{Arc, RwLock};

use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::model::CallSource;
use kagent_core::protocol::Usage;
use kagent_providers::config::ModelEntry;
use kagent_providers::price::TokenPrice;
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;

use super::Guard;
use crate::settings::Settings;
use crate::usage::store::{Counters, Window};
use crate::usage::UsageHub;

fn row(id: &str) -> ModelEntry {
    ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }
}

fn guard() -> (tempfile::TempDir, Guard) {
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    providers.add_from_template("anthropic", None, None, Some("sk-ant-test-0000".into()), Default::default(), None).unwrap();
    providers.add_from_template("gemini", None, None, Some("g-test-0000".into()), Default::default(), None).unwrap();
    providers.add_from_template("ollama", None, Some("http://127.0.0.1:11434/v1".into()), None, Default::default(), None).unwrap();
    providers
        .update("anthropic", |p| {
            p.models.push(row("claude-fable-5-2"));
            let mut euro = row("claude-euro");
            euro.capabilities.token_price = Some(TokenPrice::new("1", "2", None, None, "EUR").unwrap());
            p.models.push(euro);
        })
        .unwrap();
    providers.update("gemini", |p| p.models.push(row("flash"))).unwrap();
    providers.update("ollama", |p| p.models.push(row("qwen"))).unwrap();
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    let (tx, _rx) = broadcast::channel(16);
    let usage = UsageHub::new(Counters::memory().unwrap(), providers.clone(), settings.clone(), tx);
    (dir, Guard { settings, providers, usage })
}

#[test]
fn the_guard_sees_a_template_price_and_says_why_it_cannot_see_the_others() {
    let (_d, g) = guard();
    assert_eq!(g.price("anthropic::claude-fable-5-2"), Priced::Input(8_000_000), "8 USD per million input tokens");
    assert_eq!(g.price("ollama::qwen"), Priced::Free);
    assert_eq!(g.price("gemini::flash"), Priced::Unseen("no price is set for gemini::flash: the spend guard cannot see it".into()));
    let Priced::Unseen(euro) = g.price("anthropic::claude-euro") else { panic!("a price in another currency is not converted") };
    assert!(euro.contains("priced in EUR") && euro.contains("counts USD"), "{euro}");
}

#[test]
fn a_request_with_cache_parts_costs_each_at_its_price_and_adds_to_its_conversation_and_day() {
    let (_d, g) = guard();
    let usage = Usage { input_tokens: 250_000, cache_read_tokens: 200_000, cache_write_tokens: 40_000, output_tokens: 1_000, ..Default::default() };
    let now = g.usage.now_local();
    // The client counts the answer (UsageSink), the loop charges the conversation.
    g.usage.count_at(now, "anthropic", "claude-fable-5-2", CallSource::Chat, &usage);
    let charge = g.answered("conv-1", "anthropic::claude-fable-5-2", &usage);
    assert_eq!(charge, Charge { micro: Some(560_000), currency: "USD".into(), estimated: true }, "0.56 USD: 10,000 uncached, 200,000 read, 40,000 written, 1,000 out");
    let spent = g.spent("conv-1");
    assert_eq!((spent.conversation, spent.day), (560_000, 560_000));
    assert_eq!(g.spent("conv-2").conversation, 0, "another conversation spent nothing");
    let totals = g.usage.counters.totals("anthropic", Window::Day, now);
    assert_eq!((totals.cost_usd, totals.estimated, totals.unpriced), (Some(0.56), 1, 0));
}

#[test]
fn an_unpriced_request_is_unknown_not_zero_and_a_local_one_costs_nothing() {
    let (_d, g) = guard();
    let usage = Usage { input_tokens: 1_000, output_tokens: 10, ..Default::default() };
    let now = g.usage.now_local();
    g.usage.count_at(now, "gemini", "flash", CallSource::Chat, &usage);
    assert_eq!(g.answered("c", "gemini::flash", &usage).micro, None);
    let totals = g.usage.counters.totals("gemini", Window::Day, now);
    assert_eq!((totals.cost_usd, totals.unpriced), (None, 1), "unknown, never $0.00");
    g.usage.count_at(now, "ollama", "qwen", CallSource::Chat, &usage);
    assert_eq!(g.answered("c", "ollama::qwen", &usage).micro, Some(0));
    assert_eq!(g.usage.counters.totals("ollama", Window::Day, now).unpriced, 0);
    // A cost the provider reported wins over the estimate.
    let reported = Usage { cost: Some(0.03), ..usage.clone() };
    assert_eq!(g.answered("c", "anthropic::claude-fable-5-2", &reported), Charge { micro: Some(30_000), currency: "USD".into(), estimated: false });
    assert_eq!(g.spent("c").conversation, 30_000, "the unknown and the free add nothing");
}

#[test]
fn the_caps_are_the_settings_and_only_the_owner_sets_them() {
    let (_d, g) = guard();
    assert_eq!(g.caps().per_day, Some(5_000_000));
    g.settings.write().unwrap().patch(serde_json::json!({"spend": {"perDay": "12"}})).unwrap();
    assert_eq!(g.caps().per_day, Some(12_000_000), "read at every request");
    assert!(crate::settings_tool::keys::is_protected("spend.perDay") && crate::settings_tool::keys::is_protected("spend"));
}

#[test]
fn a_model_with_a_price_in_any_currency_is_paid_and_a_local_or_unpriced_one_is_not() {
    // compaction.md section 1: `maxContextTokensPaid` for a model whose price in use is greater than zero (spend.md section 1).
    let (_d, g) = guard();
    assert!(g.paid("anthropic::claude-fable-5-2"), "the template's price");
    assert!(g.paid("anthropic::claude-euro"), "priced in EUR: the guard cannot count it, but it costs money");
    assert!(!g.paid("ollama::qwen"), "a local model");
    assert!(!g.paid("gemini::flash"), "no price: the usual line");
}
