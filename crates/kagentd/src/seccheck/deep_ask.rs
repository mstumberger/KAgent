//! The requests of a deep audit (security-checks.md sections 21.1 and 21.4, rules A1, A3 and A5; security work): the budget, and one
//! conversation with the three tools. A conversation lives in memory only, and no error text of a provider leaves this file.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use kagent_core::agent::spend::rules::{input_cost, judge, Judge, Verdict};
use kagent_core::agent::spend::Priced;
use kagent_core::model::{ModelOptions, ModelRequest, ModelResponse, CALL_PROJECT};
use kagent_core::protocol::{Message, ToolCall};
use serde_json::Value;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::code;
use super::deep_files::Files;
use super::deep_model::{Brain, Reader};
use super::deep_tools::{self, Answered};
use super::settings::Target;
use super::SecCheck;

/// Rule A5: the most model requests and minutes of one run.
pub const AUDIT_REQUESTS_MAX: u32 = 200;
pub const AUDIT_MINUTES_MAX: u64 = 30;
/// The most one request may take.
const REQUEST_SECS: u64 = 300;
/// Tool calls of one answer that are done.
const CALLS_MAX: usize = 6;
const OUTPUT_TOKENS: u64 = 4096;
/// Characters of a conversation, whatever the window.
const TALK_MIN: usize = 9_000;
const TALK_MAX: usize = 150_000;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub requests: u32,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { requests: AUDIT_REQUESTS_MAX, time: Duration::from_secs(AUDIT_MINUTES_MAX * 60) }
    }
}

impl Limits {
    /// The two limits as every run holds them: never more than the constants, whatever was asked for.
    pub fn held(self) -> Self {
        Self { requests: self.requests.min(AUDIT_REQUESTS_MAX), time: self.time.min(Duration::from_secs(AUDIT_MINUTES_MAX * 60)) }
    }
}

/// Why a run ends before it is through, in KAgent's own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Early {
    Requests,
    Time,
    Spending,
    Permission,
    Model,
    Files,
}

impl Early {
    pub fn why(self) -> &'static str {
        match self {
            Self::Requests => "the limit of model requests was reached",
            Self::Time => "the time was over",
            Self::Spending => "a spending limit was reached (Settings -> Usage)",
            Self::Permission => "the model may no longer read this code",
            Self::Model => "the model did not answer",
            Self::Files => "the files could not be read",
        }
    }
}

/// What a run has used; the page reads it while the run goes on.
#[derive(Debug, Default)]
pub struct Used {
    pub requests: AtomicU32,
    /// Calls of a tool that does not exist.
    pub refused: AtomicU32,
    /// The area being read, from 1.
    pub area: AtomicU32,
}

/// One run's way to its model.
pub struct Asker<'a> {
    pub sec: &'a SecCheck,
    pub brain: &'a Brain,
    pub target: &'a Target,
    pub reader: &'a Reader,
    pub files: Arc<Files>,
    pub used: Arc<Used>,
    pub until: Instant,
    pub stop: CancellationToken,
}

/// What one conversation is about and how long it may go on.
pub struct Talk<'t> {
    pub system: &'t str,
    pub first: String,
    pub steps: u32,
    /// The shape of the last answer, for a model that can be held to one.
    pub shape: Value,
}

fn size(messages: &[Message]) -> usize {
    messages.iter().map(|m| m.content.len() + m.reasoning.as_ref().map_or(0, String::len) + m.tool_calls.iter().map(|c| c.input.to_string().len() + 40).sum::<usize>()).sum()
}

impl Asker<'_> {
    /// The caps and the ask line of the spend guard, as for work nobody watches: never a card.
    fn may_spend(&self, chars: usize) -> Result<(), Early> {
        let Priced::Input(per_m) = self.brain.spend.price(&self.reader.model_ref) else { return Ok(()) };
        let caps = self.brain.spend.caps();
        let estimate = input_cost(chars.div_ceil(3) as u64, per_m);
        let asked = Judge { caps: &caps, estimate, spent: self.brain.spend.spent(&self.conversation()), attended: false, cover: None, wrapping: true };
        match judge(&asked) {
            Verdict::Send => Ok(()),
            _ => Err(Early::Spending),
        }
    }

    /// The name the spend guard counts an audit under.
    fn conversation(&self) -> String {
        format!("seccheck-audit-{}", self.target.id)
    }

    /// Everything that is asked before one request goes out; it is counted before it is sent.
    fn admit(&self, chars: usize) -> Result<Duration, Early> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Early::Time);
        }
        if !self.sec.still_may_read(self.target, self.reader) {
            return Err(Early::Permission);
        }
        self.may_spend(chars)?;
        let max = self.brain.limits.held().requests;
        self.used.requests.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < max).then_some(n + 1)).map_err(|_| Early::Requests)?;
        Ok(left.min(Duration::from_secs(REQUEST_SECS)))
    }

    /// One request, made once more when it fails.
    async fn request(&self, talk: &Talk<'_>, messages: &[Message], last: bool) -> Result<ModelResponse, Early> {
        let tools = if last { Vec::new() } else { deep_tools::specs() };
        let chars = talk.system.len() + size(messages) + tools.iter().map(|t| t.description.len() + t.input_schema.to_string().len()).sum::<usize>();
        for _ in 0..2 {
            let time = self.admit(chars)?;
            let request = ModelRequest {
                model_ref: self.reader.model_ref.clone(),
                system: talk.system.to_string(),
                messages: messages.to_vec(),
                tools: tools.clone(),
                options: ModelOptions { max_output_tokens: Some(OUTPUT_TOKENS), response_schema: last.then(|| talk.shape.clone()), ..Default::default() },
                layout: Default::default(),
            };
            let (deltas, _unread) = tokio::sync::mpsc::unbounded_channel();
            let asked = CALL_PROJECT.scope(Some(self.target.value.clone()), self.brain.client.complete(request, deltas, self.stop.child_token()));
            // Why it failed is not kept: a provider can repeat the request in its error.
            if let Ok(Ok(answer)) = tokio::time::timeout(time, asked).await {
                self.brain.spend.answered(&self.conversation(), &self.reader.model_ref, &answer.usage);
                return Ok(answer);
            }
        }
        Err(if self.until <= Instant::now() { Early::Time } else { Early::Model })
    }

    async fn run_tool(&self, call: &ToolCall) -> Result<Answered, Early> {
        let (files, name, input) = (self.files.clone(), call.name.clone(), call.input.clone());
        let work = code::blocking(move |stop| Ok(deep_tools::execute(&files, &name, &input, stop)));
        tokio::time::timeout_at(self.until, work).await.map_err(|_| Early::Time)?.map_err(|_| Early::Files)
    }

    /// One conversation: the model reads with the tools until it answers in the form `read` takes. `None`: it gave no such answer.
    pub async fn talk<T>(&self, talk: Talk<'_>, read: impl Fn(&str) -> Option<T>) -> Result<Option<T>, Early> {
        let room = usize::try_from(self.reader.window.saturating_sub(OUTPUT_TOKENS + 2000)).unwrap_or(usize::MAX).saturating_mul(3).clamp(TALK_MIN, TALK_MAX);
        let mut messages = vec![Message::user(talk.first.clone())];
        let mut answer_now = false;
        for step in 1..=talk.steps {
            let last = answer_now || step == talk.steps;
            if last && step > 1 && !answer_now {
                messages.push(Message::user("This is the last request: answer now, with the JSON only."));
            }
            let answer = self.request(&talk, &messages, last).await?;
            let unknown = answer.tool_calls.iter().filter(|c| ![deep_tools::LIST, deep_tools::READ, deep_tools::SEARCH].contains(&c.name.as_str())).count();
            self.used.refused.fetch_add(u32::try_from(unknown).unwrap_or(u32::MAX), Ordering::SeqCst);
            // On the last request there are no tools, so a call of one is not done.
            if last || answer.tool_calls.is_empty() {
                let done = read(&answer.text);
                if done.is_some() || last {
                    return Ok(done);
                }
                messages.push(Message::assistant(answer.text, Vec::new()));
                messages.push(Message::user("That is not the JSON that was asked for. Answer now, with the JSON only."));
                answer_now = true;
                continue;
            }
            let calls = answer.tool_calls.clone();
            let mut said = Message::assistant(answer.text, answer.tool_calls);
            (said.provider_state, said.reasoning) = (answer.provider_state, answer.reasoning);
            messages.push(said);
            for (n, call) in calls.iter().enumerate() {
                let done = if n < CALLS_MAX { self.run_tool(call).await? } else { Answered { text: format!("not done: at most {CALLS_MAX} calls in one answer."), error: true } };
                let fits = size(&messages) + done.text.len() <= room;
                messages.push(match fits {
                    true => Message::tool_result(call, done.text, done.error),
                    false => Message::tool_result(call, "not done: this answer is too long for what is left of the conversation. Ask for fewer lines, or answer now.", true),
                });
            }
            if size(&messages) + 2000 > room {
                messages.push(Message::user("There is no room for more reading. Answer now, with the JSON only."));
                answer_now = true;
            }
        }
        Ok(None)
    }
}
