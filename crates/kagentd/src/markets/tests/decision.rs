//! A pass with a decision model (decision.md section 6): the label it gives, and the chat path when it fails or is not set.

use std::sync::atomic::Ordering;

use async_trait::async_trait;
use serde_json::json;

use super::*;
use crate::markets::classify::ModelPort;
use crate::markets::decision::tests::FakeDecision;
use crate::markets::types::{Asset, AssetClass};

/// The chat path: it answers `regulation` and counts the asks.
#[derive(Default)]
struct Chat(std::sync::atomic::AtomicUsize);

#[async_trait]
impl ModelPort for Chat {
    async fn ask(&self, _prompt: &str, _cfg: &MarketsSection) -> Result<Option<(String, String)>, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Some(("{\"event_type\":\"regulation\"}".into(), "local".into())))
    }
}

async fn pass(decision: FakeDecision) -> (Rig, Arc<FakeDecision>, Arc<Chat>) {
    let when = chrono::DateTime::from_timestamp(T0 - 300, 0).unwrap().to_rfc2822();
    let titles = ["Bitcoin ETF inflows rise again for BTC", "Miners of Bitcoin cut costs in Texas"];
    let items: String = titles.iter().enumerate().map(|(n, t)| format!("<item><title>{t}</title><link>https://n{n}.example/s</link><pubDate>{when}</pubDate></item>")).collect();
    let feed = format!("<rss><channel>{items}</channel></rss>");
    let r = rig(&[("/f", Reply::ok("text/xml", feed.as_bytes()))]).await;
    r.set(json!({"markets": {"enabled": true}}));
    crate::markets::watchlist::save(r.dir.path(), crate::markets::watchlist::Watchlist { assets: vec![Asset { ticker: "BTC".into(), name: "Bitcoin".into(), aliases: vec![], class: AssetClass::Crypto }], ..Default::default() }).unwrap();
    let (decision, chat) = (Arc::new(decision), Arc::new(Chat::default()));
    r.markets.set_decision(decision.clone());
    r.markets.set_model(chat.clone());
    let changed = r.markets.read_feed(&r.def("f", "/f"), true).await;
    assert_eq!(changed.len(), 2);
    r.markets.enrich(&changed).await;
    (r, decision, chat)
}

fn labels(r: &Rig) -> Vec<(String, String)> {
    r.markets.store.events_since(0, 10).iter().map(|e| e.opinion.as_ref().map(|o| (o.event_type.clone(), o.by.clone())).unwrap()).collect()
}

#[tokio::test]
async fn a_decision_model_labels_the_headlines_and_the_chat_model_is_not_asked() {
    let (r, decision, chat) = pass(FakeDecision::default()).await;
    assert_eq!((decision.calls.load(Ordering::SeqCst), chat.0.load(Ordering::SeqCst)), (2, 0));
    assert_eq!(labels(&r), vec![("hack".to_string(), "decision".to_string()); 2]);
    assert!(decision.asked.lock().unwrap().iter().all(|q| q.state["headline"].as_str().unwrap().contains("Bitcoin")));
}

#[tokio::test]
async fn an_error_of_the_decision_model_falls_back_to_the_chat_path() {
    let (r, decision, chat) = pass(FakeDecision { fails: true, ..Default::default() }).await;
    assert_eq!((decision.calls.load(Ordering::SeqCst), chat.0.load(Ordering::SeqCst)), (1, 2), "one failure ends the decision calls of this pass");
    assert_eq!(labels(&r), vec![("regulation".to_string(), "local".to_string()); 2]);
    assert!(!r.markets.decision_log.warn(T0 + 599, &anyhow::anyhow!("no")), "the line was written in this pass");
}

#[tokio::test]
async fn an_empty_setting_is_the_chat_path() {
    let (r, decision, chat) = pass(FakeDecision { set: false, ..Default::default() }).await;
    assert_eq!((decision.calls.load(Ordering::SeqCst), chat.0.load(Ordering::SeqCst)), (0, 2));
    assert_eq!(labels(&r), vec![("regulation".to_string(), "local".to_string()); 2]);
}
