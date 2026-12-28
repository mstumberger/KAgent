//! The call to a decision model (decision.md section 3): `POST <base>/systemone` of llama.cpp's server. It reads a `state` and answers
//! typed questions about it with numbers and one of the caller's own options; it writes no text. The request is checked before it is
//! sent and the answer is read strictly (`answer`): an error is never an answer, and there is no default one.
//!
//! The `state` is untrusted text and travels as data inside a JSON value. The instructions are the caller's own fixed text.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{bail, ensure, Context as _};
use serde_json::{json, Value};

use crate::config::{ApiType, ProviderEntry};

mod answer;

/// The whole call: sending, the wait and the answer. No retry inside it.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The longest request body, in bytes.
pub const MAX_BODY: usize = 64 * 1024;
/// The longest answer that is read, in bytes: the largest one (16 questions of 64 options) is far below it.
const MAX_ANSWER: usize = 1024 * 1024;
/// How much of the server's own message an error carries, in characters.
const MAX_MESSAGE: usize = 300;

/// One question about the state. `noul` and `score` are the server's words for the last two.
#[derive(Debug, Clone, PartialEq)]
pub enum Question {
    /// Pick one option: its key, and what it means.
    Choice { instructions: String, options: BTreeMap<String, Option<String>> },
    /// The probability of yes; what yes and no mean, when that needs saying.
    YesNo { instructions: String, yes: Option<String>, no: Option<String> },
    /// A level, described lowest first.
    Level { instructions: String, levels: Vec<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecisionRequest {
    /// What the questions are about: a string, an object or an array.
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
}

/// Every probability and confidence is within 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Choice { choice: String, probabilities: BTreeMap<String, f64>, confidence: f64 },
    YesNo { yes: f64 },
    /// The expected level, counted from 0: a real number, not an index.
    Level { level: f64, probabilities: Vec<f64>, confidence: f64 },
}

/// An answer to every question that was asked, and to no other.
#[derive(Debug, Clone, PartialEq)]
pub struct DecisionAnswers {
    pub answers: BTreeMap<String, Answer>,
    pub input_tokens: u64,
}

/// `^[a-z][a-z0-9_]{0,31}$`
fn valid_id(id: &str) -> bool {
    id.len() <= 32 && id.starts_with(|c: char| c.is_ascii_lowercase()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Question {
    fn instructions(&self) -> &str {
        match self {
            Self::Choice { instructions, .. } | Self::YesNo { instructions, .. } | Self::Level { instructions, .. } => instructions,
        }
    }

    fn check(&self, id: &str) -> anyhow::Result<()> {
        ensure!((1..=2000).contains(&self.instructions().chars().count()), "question {id}: the instructions are 1 to 2000 characters");
        match self {
            Self::Choice { options, .. } => {
                ensure!((2..=64).contains(&options.len()), "question {id}: a choice has 2 to 64 options, not {}", options.len());
                ensure!(options.keys().all(|k| (1..=64).contains(&k.chars().count())), "question {id}: an option is 1 to 64 characters");
            }
            Self::Level { levels, .. } => ensure!((2..=10).contains(&levels.len()), "question {id}: a level has 2 to 10 levels, not {}", levels.len()),
            Self::YesNo { .. } => {}
        }
        Ok(())
    }

    fn wire(&self) -> Value {
        match self {
            Self::Choice { instructions, options } => json!({"type": "choice", "instructions": instructions, "criteria": options}),
            Self::Level { instructions, levels } => json!({"type": "score", "instructions": instructions, "criteria": levels}),
            Self::YesNo { instructions, yes, no } => {
                let mut q = json!({"type": "noul", "instructions": instructions});
                let criteria: BTreeMap<&str, &String> = [("true", yes), ("false", no)].into_iter().filter_map(|(k, v)| Some((k, v.as_ref()?))).collect();
                if !criteria.is_empty() {
                    q["criteria"] = json!(criteria);
                }
                q
            }
        }
    }
}

impl DecisionRequest {
    /// The limits of decision.md section 3, but for the size of the body; an error names the question.
    pub fn check(&self) -> anyhow::Result<()> {
        ensure!(matches!(self.state, Value::String(_) | Value::Object(_) | Value::Array(_)), "the state is a string, an object or an array");
        ensure!((1..=16).contains(&self.questions.len()), "1 to 16 questions, not {}", self.questions.len());
        for (id, q) in &self.questions {
            ensure!(valid_id(id), "question {id:?}: an id is 1 to 32 characters of a-z, 0-9 and _, starting with a letter");
            q.check(id)?;
        }
        Ok(())
    }

    /// The checked body of the request.
    fn body(&self, model: &str) -> anyhow::Result<Vec<u8>> {
        self.check()?;
        let questions: BTreeMap<&String, Value> = self.questions.iter().map(|(id, q)| (id, q.wire())).collect();
        let body = serde_json::to_vec(&json!({"model": model, "state": self.state, "questions": questions}))?;
        ensure!(body.len() <= MAX_BODY, "the request is {} bytes, more than the {MAX_BODY} a decision may have: shorten the state", body.len());
        Ok(body)
    }
}

/// Ask `model` of `provider`. The caller has checked who may be asked (`Decider` in the daemon) and has reached KAgent's own router.
pub async fn decide(http: &reqwest::Client, provider: &ProviderEntry, model: &str, request: &DecisionRequest) -> anyhow::Result<DecisionAnswers> {
    decide_within(http, provider, model, request, TIMEOUT).await
}

async fn decide_within(http: &reqwest::Client, provider: &ProviderEntry, model: &str, request: &DecisionRequest, limit: Duration) -> anyhow::Result<DecisionAnswers> {
    ensure!(provider.enabled, "provider '{}' is disabled", provider.id);
    let api_type = provider.models.iter().find(|m| m.id == model).and_then(|m| m.api_type).unwrap_or(provider.api.api_type);
    ensure!(api_type == ApiType::OpenaiChatCompletions, "{model}: a decision model is asked through an OpenAI chat completions provider, not {}", api_type.as_str());
    crate::router::ensure_reached(provider)?;
    let body = request.body(model)?;
    let send = crate::embeddings::with_key(http.post(crate::routing::decide_url(&provider.api)).header("content-type", "application/json").body(body), provider);
    let (status, text) = tokio::time::timeout(limit, exchange(send)).await.map_err(|_| anyhow::anyhow!("{model} did not answer within {} s (timed out)", limit.as_secs_f32()))??;
    if status.as_u16() == 501 {
        bail!("{model} is not a decision model");
    }
    if !status.is_success() {
        bail!("provider error {status}{}", server_message(provider, &text).map(|m| format!(": {m}")).unwrap_or_default());
    }
    answer::read(&serde_json::from_slice(&text).ok().context("the decision model's answer is not JSON")?, request)
}

async fn exchange(send: reqwest::RequestBuilder) -> anyhow::Result<(reqwest::StatusCode, Vec<u8>)> {
    // An address can hold a key: it is left out of the error.
    let failed = |e: reqwest::Error| anyhow::anyhow!("request failed: {:#}", anyhow::Error::from(e.without_url()));
    let mut response = send.send().await.map_err(failed)?;
    let mut text = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        ensure!(text.len() + chunk.len() <= MAX_ANSWER, "the decision model's answer is too long");
        text.extend_from_slice(&chunk);
    }
    Ok((response.status(), text))
}

/// `error.message` of an error body, in one line and cut; without the provider's key or a value of its headers, should the server repeat
/// one. A body of another shape is not quoted.
fn server_message(provider: &ProviderEntry, body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let mut message = v.pointer("/error/message")?.as_str()?.to_string();
    for secret in provider.api.headers.values().chain([&provider.api_key]).filter(|s| !s.is_empty()) {
        message = message.replace(secret.as_str(), "***");
    }
    Some(message.chars().take(MAX_MESSAGE).map(|c| if c.is_control() { ' ' } else { c }).collect())
}

#[cfg(test)]
mod tests;
