//! What a run's lines become (coders.md section 2): messages in the child session, the card's last action, files and tail, and at
//! the end the verdict. Every text passes the redactor before it is stored or reported. The tool's output is data: text in it that
//! looks like an instruction is stored and shown, and nothing here acts on it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use kagent_core::agent::children::live::ActionStatus;
use kagent_core::agent::children::{cut, report_line, ChildStatus, CoderEnd, CoderTool};
use kagent_core::agent::{Agent, Streamed};
use kagent_core::protocol::{Message, ToolCall, Via};
use kagent_core::workflow::usage::Reported;

use super::adapter::{summary, touched, Adapter, Event, Verdict};

pub type Redact = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// A tool result is stored cut at this many characters.
pub const RESULT_CHARS: usize = 8_000;

pub struct Feed {
    agent: Arc<Agent>,
    id: String,
    redact: Redact,
    adapter: Arc<dyn Adapter>,
    pending: HashMap<String, ToolCall>,
    final_verdict: Option<Verdict>,
    last_text: String,
    errors: Vec<String>,
    turns: u64,
    cost: Option<f64>,
    /// Tokens the steps reported; a step that said a value out of range makes the sum one that the totals refuse (u64::MAX / NaN).
    tokens_in: Option<u64>,
    tokens_out: Option<u64>,
    /// The model the run asked for; empty: none.
    asked: String,
    /// The model the tool reported it used.
    used: Option<String>,
    /// Lines of the stream that were understood, and the rest of stdout (plain text).
    pub recognised: usize,
    plain: String,
    /// Events that were counted and not stored (reasoning, usage, unknown lines).
    pub ignored: usize,
    /// The tool's own conversation id once it is known (a resume knows it from the start): the report names it (coders.md section 7.3).
    pub session: Option<String>,
    /// A resume: the tool reports the whole conversation's cost, earlier runs included (the facts), so this run books none and says so.
    pub resumed: bool,
}

impl Feed {
    pub fn new(agent: Arc<Agent>, id: String, redact: Redact, adapter: Arc<dyn Adapter>, asked: String) -> Self {
        Self { agent, id, redact, adapter, pending: HashMap::new(), final_verdict: None, last_text: String::new(), errors: Vec::new(), turns: 0, cost: None, tokens_in: None, tokens_out: None, asked, used: None, recognised: 0, plain: String::new(), ignored: 0, session: None, resumed: false }
    }

    /// One line of stdout.
    pub async fn line(&mut self, line: &str) {
        match self.adapter.parse_line(line) {
            Some(events) => {
                self.recognised += 1;
                for event in events {
                    self.event(event).await;
                }
            }
            None => {
                if self.plain.len() < 200_000 {
                    self.plain.push_str(line);
                    self.plain.push('\n');
                }
            }
        }
    }

    async fn event(&mut self, event: Event) {
        match event {
            Event::Session(id) => {
                // Only an id the index could list is named in the report: the tool's text is data.
                if kagent_core::agent::children::history::is_session_id(&id) {
                    self.session = Some(id.to_ascii_lowercase());
                }
                self.agent.coder_session_id(&self.id, &id).await
            }
            // The tool's words are data: only something shaped like a model name is kept (`<synthetic>` and the like are not).
            Event::Model(model) => {
                if reported_model(&model) && (self.redact)(&model) == model && self.used.as_deref() != Some(model.as_str()) {
                    self.agent.coder_model_used(&self.id, &model).await;
                    self.used = Some(model);
                }
            }
            Event::Text(text) => {
                let text = (self.redact)(text.trim());
                if text.is_empty() {
                    return;
                }
                self.last_text = text.clone();
                self.agent.coder_said(&self.id, &text);
                self.store(Message::assistant(text, vec![])).await;
            }
            Event::Call { id, name, input } => {
                // A tool that prints a call at its start and again with its result (Codex): the second is the same call.
                if self.pending.contains_key(&id) {
                    self.ignored += 1;
                    return;
                }
                let line = (self.redact)(&summary(&name, &input));
                self.agent.coder_call(&self.id, &name, &line, touched(&name, &input), None);
                let call = ToolCall { id: id.clone(), name, input };
                self.store(Message::assistant("", vec![call.clone()])).await;
                self.pending.insert(id, call);
            }
            Event::Result { id, text, is_error } => {
                let Some(call) = self.pending.remove(&id) else {
                    self.ignored += 1;
                    return;
                };
                let text = (self.redact)(cut(text.trim(), RESULT_CHARS));
                let line = (self.redact)(&summary(&call.name, &call.input));
                self.agent.coder_call(&self.id, &call.name, &line, None, Some(if is_error { ActionStatus::Error } else { ActionStatus::Done }));
                self.store(Message::tool_result(&call, text, is_error)).await;
            }
            Event::Turn(cost) => {
                self.turns += 1;
                self.streamed();
                if let Some(c) = cost {
                    // A cost that is negative or not finite is data to refuse: the sum becomes NaN, which the totals do not take.
                    *self.cost.get_or_insert(0.0) += if c.is_finite() && c >= 0.0 { c } else { f64::NAN };
                }
            }
            Event::Tokens { input, output } => {
                for (sum, n) in [(&mut self.tokens_in, input), (&mut self.tokens_out, output)] {
                    if let Some(n) = n {
                        *sum = Some(sum.unwrap_or(0).saturating_add(n));
                    }
                }
                self.streamed();
            }
            Event::Final(v) => self.final_verdict = Some(v),
            Event::Error(message) => self.errors.push((self.redact)(&message)),
            Event::Ignored => self.ignored += 1,
        }
    }

    /// What the stream has counted so far goes to the engine's budget (workflows.md section 17.4): after the fact, at each event.
    fn streamed(&self) {
        self.agent.coder_streamed(&self.id, Streamed { requests: self.turns, input_tokens: self.tokens_in, output_tokens: self.tokens_out });
    }

    async fn store(&self, message: Message) {
        if let Err(e) = self.agent.append_external(&self.id, vec![message]).await {
            tracing::warn!(run = %self.id, "a coder run's message was not stored: {e:#}");
        }
    }

    /// The job, as the first message of the session.
    pub async fn job(&self, text: &str) {
        self.store(Message::user(text).with_via(Via::Agent)).await;
    }

    /// The end of the run: the calls left without a result are closed in the transcript, and the verdict is made from what the
    /// tool said, how the process ended and what it wrote to stderr.
    pub async fn conclude(mut self, exit: Option<i32>, stderr: &str, tool: CoderTool, folder: &Path) -> CoderEnd {
        let mut left: Vec<ToolCall> = self.pending.drain().map(|(_, c)| c).collect();
        left.sort_by(|a, b| a.id.cmp(&b.id));
        for call in &left {
            self.store(Message::tool_result(call, "(the run ended before this call had a result)", true)).await;
        }
        let stderr_tail = (self.redact)(&tail(stderr, 2000));
        let verdict = self.final_verdict.take().or_else(|| if self.recognised == 0 && exit == Some(0) { self.adapter.plain_verdict(&(self.redact)(&self.plain)) } else { None });
        let mut v = match verdict {
            Some(v) => v,
            // A tool without a result line (OpenCode): the last text is the answer when it exited 0 and reported no error.
            None if !self.adapter.has_result_line() && exit == Some(0) && self.errors.is_empty() && !self.last_text.is_empty() => Verdict { ok: true, text: self.last_text.clone(), ..Default::default() },
            None => {
                let why = if let Some(e) = self.errors.first() {
                    e.clone()
                } else if self.recognised == 0 && stderr_tail.is_empty() {
                    "the tool printed nothing".to_string()
                } else if exit == Some(0) {
                    "the tool ended without a result".to_string()
                } else {
                    format!("the tool exited with {}{}", exit.map_or("a signal".to_string(), |c| format!("code {c}")), if stderr_tail.is_empty() { String::new() } else { format!(": {stderr_tail}") })
                };
                let limit = self.adapter.usage_limit(&why).or_else(|| self.adapter.usage_limit(&stderr_tail));
                Verdict { ok: false, text: self.last_text.clone(), error: Some(why), limit, ..Default::default() }
            }
        };
        // A limit the stream said before an end line that does not (Claude Code's rate limit event): the words with the reset time win.
        if !v.ok && v.limit.is_none() {
            v.limit = self.errors.iter().find_map(|e| self.adapter.usage_limit(e));
        }
        if v.turns.is_none() && self.turns > 0 {
            v.turns = Some(self.turns);
        }
        if v.cost.is_none() {
            v.cost = self.cost;
        }
        // A verdict that carries no text (a stream whose end line has none, Codex's `turn.completed`): the last thing the tool said.
        if v.text.trim().is_empty() {
            v.text = self.last_text.clone();
        }
        v.text = (self.redact)(&v.text);
        if self.resumed {
            v.cost = None;
        }
        let usage = Reported { model: self.used.clone(), requests: v.turns, input_tokens: v.input_tokens.or(self.tokens_in), output_tokens: v.output_tokens.or(self.tokens_out), cost: v.cost };
        let named = match &self.used {
            Some(used) => used.clone(),
            None if !self.asked.is_empty() => format!("{} (asked, model not reported)", self.asked),
            None => String::new(),
        };
        let mut detail = report_line(tool, &named, folder, v.turns, v.cost.filter(|c| c.is_finite() && *c >= 0.0), &v.denied);
        if self.resumed {
            detail.push_str(", cost unknown");
        }
        if let Some(id) = &self.session {
            detail.push_str(&format!(", resume {id}"));
        }
        let error = match (&v.limit, &v.error) {
            (Some(said), _) => Some(format!("usage limit reached: {}", (self.redact)(said))),
            (None, e) => e.as_ref().map(|e| (self.redact)(e)),
        };
        CoderEnd { status: if v.ok { ChildStatus::Done } else { ChildStatus::Failed }, text: v.text, detail, error, usage }
    }
}

/// Whether a tool's word is a model name: letters, digits and `. _ : / @ + - [ ]`, at most 100, starting with a letter or digit.
fn reported_model(model: &str) -> bool {
    model.len() <= 100 && model.starts_with(|c: char| c.is_ascii_alphanumeric()) && model.chars().all(|c| c.is_ascii_alphanumeric() || "._:/@+-[]".contains(c))
}

fn tail(text: &str, chars: usize) -> String {
    let t = text.trim();
    let n = t.chars().count();
    if n <= chars { t.to_string() } else { t.chars().skip(n - chars).collect() }
}
