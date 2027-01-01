//! A scripted reviewer for the deep audit: no real model, no network. It keeps every request it was sent.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::protocol::{ToolCall, Usage};
use kagent_providers::ProviderStore;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::checks::Outcome;
use super::deep_ask::Limits;
use super::deep_model::Brain;
use super::runs::Ended;
use super::settings::Target;
use super::test_rig::{rig, Rig};
use super::Refusal;

pub type Answers = dyn Fn(&ModelRequest, usize) -> anyhow::Result<ModelResponse> + Send + Sync;

pub struct Reviewer {
    pub asked: Mutex<Vec<ModelRequest>>,
    answers: Box<Answers>,
    /// Never answers; for Stop.
    pub hangs: std::sync::atomic::AtomicBool,
    /// How long each answer takes. The clock is the runtime's own from the first request on, so no test waits for it.
    pub slow: Mutex<Option<std::time::Duration>>,
}

#[async_trait]
impl ModelClient for Reviewer {
    async fn complete(&self, r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        let n = {
            let mut asked = self.asked.lock().unwrap();
            asked.push(r.clone());
            asked.len()
        };
        if self.hangs.load(SeqCst) {
            std::future::pending::<()>().await;
        }
        let slow = *self.slow.lock().unwrap();
        if let Some(time) = slow {
            if n == 1 {
                tokio::time::pause();
            }
            tokio::time::sleep(time).await;
        }
        (self.answers)(&r, n)
    }
}

pub struct Purse {
    pub price: Mutex<Priced>,
    pub caps: Mutex<Caps>,
    pub answered: AtomicUsize,
    /// What one answer costs.
    pub each: std::sync::atomic::AtomicI64,
}

impl Spend for Purse {
    fn caps(&self) -> Caps {
        self.caps.lock().unwrap().clone()
    }
    fn price(&self, _: &str) -> Priced {
        self.price.lock().unwrap().clone()
    }
    fn spent(&self, _: &str) -> Spent {
        let spent = self.each.load(SeqCst) * self.answered.load(SeqCst) as i64;
        Spent { conversation: spent, day: spent }
    }
    fn answered(&self, _: &str, _: &str, _: &Usage) -> Charge {
        self.answered.fetch_add(1, SeqCst);
        Charge { micro: None, currency: "USD".into(), estimated: false }
    }
}

pub fn text(words: &str) -> anyhow::Result<ModelResponse> {
    Ok(ModelResponse { text: words.into(), ..Default::default() })
}

pub fn calls(calls: &[(&str, Value)]) -> anyhow::Result<ModelResponse> {
    let tool_calls = calls.iter().enumerate().map(|(i, (name, input))| ToolCall { id: format!("c{i}"), name: name.to_string(), input: input.clone() }).collect();
    Ok(ModelResponse { tool_calls, ..Default::default() })
}

pub const NONE: &str = r#"{"findings": []}"#;
pub const KEEP: &str = r#"{"verdict": "keep", "reason": "there is no check above it"}"#;

pub fn reported(file: &str, from: usize, to: usize, class: &str, claim: &str) -> String {
    json!({"findings": [{"file": file, "from": from, "to": to, "class": class, "claim": claim}]}).to_string()
}

/// Whether this is a second look at one candidate.
pub fn second(r: &ModelRequest) -> bool {
    r.system.contains("prove them wrong")
}

/// Whether this conversation is about the first area.
pub fn first_area(r: &ModelRequest) -> bool {
    r.messages[0].content.contains("The area: exposed surface")
}

pub struct Audit {
    pub r: Rig,
    pub model: Arc<Reviewer>,
    pub purse: Arc<Purse>,
    pub providers: Arc<ProviderStore>,
}

pub fn audit(answers: impl Fn(&ModelRequest, usize) -> anyhow::Result<ModelResponse> + Send + Sync + 'static) -> Audit {
    audit_with(Limits::default(), answers)
}

/// A rig whose chat model is `here::m`, on this machine; `far::m` is a cloud model.
pub fn audit_with(limits: Limits, answers: impl Fn(&ModelRequest, usize) -> anyhow::Result<ModelResponse> + Send + Sync + 'static) -> Audit {
    let r = rig();
    let one = |id: &str, url: &str| json!({"id": id, "name": id, "apiKey": "k", "api": {"baseUrl": url}, "models": [{"id": "m", "name": "Model", "enabled": true, "roles": ["chat"]}, {"id": "big:cloud", "name": "Passed on", "enabled": true, "roles": ["chat"]}]});
    let file = json!({"schemaVersion": 2, "order": ["far", "here"], "providers": {"here": one("here", "http://127.0.0.1:9/v1"), "far": one("far", "https://far.example/v1")}});
    std::fs::write(r.dir.path().join("providers.json"), file.to_string()).unwrap();
    let providers = Arc::new(ProviderStore::load(r.dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    providers.set_route_source(Arc::new(|name| match name {
        "mixed" => Some(vec!["here::m".into(), "far::m".into()]),
        "inner" => Some(vec!["here::m".into()]),
        _ => None,
    }));
    let model = Arc::new(Reviewer { asked: Mutex::default(), answers: Box::new(answers), hangs: Default::default(), slow: Mutex::default() });
    let purse = Arc::new(Purse { price: Mutex::new(Priced::Free), caps: Mutex::new(Caps { currency: "USD".into(), ask_per_request: None, per_conversation_per_day: None, per_day: None }), answered: Default::default(), each: Default::default() });
    r.sec.set_brain(Brain { client: model.clone(), providers: providers.clone(), spend: purse.clone(), limits });
    let a = Audit { r, model, purse, providers };
    a.chat_model("here::m");
    a
}

impl Audit {
    pub fn chat_model(&self, model: &str) {
        let mut s = self.r.settings.write().unwrap();
        s.chat_model = model.into();
        s.fast_model = String::new();
        s.fallback_model = String::new();
    }

    pub async fn run(&self, t: &Target) -> Result<Ended, Refusal> {
        Ok(self.r.sec.start_deep_audit(&t.id, "owner").await?.done.await.unwrap())
    }

    /// Runs to the end and gives the outcome with the note.
    pub async fn ran(&self, t: &Target) -> (Outcome, String) {
        let outcome = self.run(t).await.unwrap().outcome;
        (outcome, self.r.sec.store.last_note(&t.id, "deep-audit").unwrap().unwrap_or_default())
    }

    pub fn requests(&self) -> usize {
        self.model.asked.lock().unwrap().len()
    }

    /// Everything the model was ever sent.
    pub fn sent(&self) -> String {
        self.model.asked.lock().unwrap().iter().map(|r| format!("{r:?}")).collect()
    }

    pub fn found(&self, t: &Target) -> Vec<super::findings::Finding> {
        self.r.sec.store.findings(Some(&t.id), None, self.r.sec.now()).unwrap()
    }
}
