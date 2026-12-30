//! The view of what a model request carries (context.md sections 1 and 2): its parts, counted on every request of a turn as it is
//! sent, completed with the answer's usage, kept per session in memory and sent as `contextUsage`. Outside a turn the view is an
//! estimate of the next request.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::context_detail::{self, ContextDetail, Origin};
use super::state::SessionState;
use super::system_text::SystemText;
use super::Agent;
use crate::context::{image_chars, reasoning_chars, spec_chars, CHARS_PER_TOKEN};
use crate::model::ModelRequest;
use crate::protocol::{AgentEvent, Message, Role, Usage, Via};
use crate::session::tokens::TokenTotals;
use crate::session::SessionOrigin;
use crate::tool::ToolSpec;

/// One part of a request: its characters, and its share of the tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPart {
    pub id: String,
    pub label: String,
    pub chars: u64,
    pub tokens: u64,
}

/// What the answer to the request said it used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestTokens {
    pub input: u64,
    /// The part of `input` read from the provider's prompt cache.
    pub cached: u64,
    /// The part of `input` written to the provider's prompt cache (context.md section 6.4).
    #[serde(default)]
    pub written: u64,
    pub output: u64,
    pub reasoning: u64,
}

/// `ContextUsage` of context.md section 2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    pub session_id: String,
    pub model: String,
    /// The model's context window; 0 is unknown.
    pub window: u64,
    /// The tokens at which the soft line of compaction summarizes; 0 when it never does.
    pub compact_at: u64,
    /// The provider's count of the prompt (`measured`), else the estimate.
    pub used: u64,
    pub measured: bool,
    pub parts: Vec<ContextPart>,
    /// How many tools were declared, how many messages the request carried.
    pub tools: usize,
    pub messages: usize,
    pub last: Option<RequestTokens>,
    /// What the answered request cost (spend.md section 2): `micro` null is unknown (the model has no price); none before the answer
    /// or without a guard.
    #[serde(default)]
    pub cost: Option<super::spend::Charge>,
    pub total: TokenTotals,
    pub at: DateTime<Utc>,
}

/// The parts in their order (context.md section 1).
const PARTS: [(&str, &str); 7] = [
    ("system", "System prompt"),
    ("tools", "Tools"),
    ("summary", "Summary"),
    ("messages", "Messages"),
    ("toolIo", "Tool calls and results"),
    ("reasoning", "Reasoning"),
    ("notes", "Notes and reports"),
];
const MESSAGES: usize = 3;
const TOOL_IO: usize = 4;
const NOTES: usize = 6;
/// The framing a message costs in the estimate (as `context::message_chars` counts it).
const FRAMING: usize = 16;

/// The characters of each part of a request, in the order of `PARTS`. The first `head` messages are the summary.
pub fn part_chars(system: &str, tools: &[ToolSpec], messages: &[Message], head: usize) -> [u64; 7] {
    let mut chars = [0usize; 7];
    chars[0] = system.len();
    chars[1] = tools.iter().map(spec_chars).sum();
    for (i, m) in messages.iter().enumerate() {
        chars[5] += reasoning_chars(m);
        let own = m.content.len() + FRAMING + m.images.iter().map(image_chars).sum::<usize>();
        if i < head {
            chars[2] += own;
            continue;
        }
        match m.role {
            Role::Tool => chars[TOOL_IO] += own,
            Role::Assistant => {
                chars[MESSAGES] += own;
                chars[TOOL_IO] += m.tool_calls.iter().map(|c| c.name.len() + c.input.to_string().len() + FRAMING).sum::<usize>();
            }
            Role::User if matches!(m.via, Via::Note | Via::Agent | Via::Watch) => chars[NOTES] += own,
            Role::User => chars[MESSAGES] += own,
        }
    }
    chars.map(|c| c as u64)
}

/// The estimate of a request of `chars` characters (the loop's own: `CHARS_PER_TOKEN`).
pub fn estimate(chars: &[u64]) -> u64 {
    chars.iter().sum::<u64>().div_ceil(CHARS_PER_TOKEN as u64)
}

/// The parts that have characters, with `used` split by their share; the rounding goes to the largest, so they add up to `used`.
pub fn parts_of(chars: [u64; 7], used: u64) -> Vec<ContextPart> {
    let mut parts: Vec<ContextPart> = PARTS
        .iter()
        .zip(chars)
        .filter(|(_, c)| *c > 0)
        .map(|((id, label), chars)| ContextPart { id: (*id).into(), label: (*label).into(), chars, tokens: 0 })
        .collect();
    split(&mut parts, used);
    parts
}

fn split(parts: &mut [ContextPart], used: u64) {
    let total: u64 = parts.iter().map(|p| p.chars).sum();
    if total == 0 {
        return;
    }
    for p in parts.iter_mut() {
        p.tokens = (u128::from(used) * u128::from(p.chars) / u128::from(total)) as u64;
    }
    let given: u64 = parts.iter().map(|p| p.tokens).sum();
    if let Some(largest) = parts.iter_mut().max_by_key(|p| p.chars) {
        largest.tokens += used.saturating_sub(given);
    }
}

impl ContextUsage {
    /// The view of a request before its answer: estimated.
    pub fn of_request(session_id: &str, request: &ModelRequest, head: usize, window: usize, compact_at: usize) -> Self {
        Self::counted(session_id, &request.system, request, head, window, compact_at)
    }

    /// `of_request` with `system` counted as the system text: what is sent may hold more than the request does yet (the mark).
    fn counted(session_id: &str, system: &str, request: &ModelRequest, head: usize, window: usize, compact_at: usize) -> Self {
        let chars = part_chars(system, &request.tools, &request.messages, head);
        let used = estimate(&chars);
        Self {
            session_id: session_id.into(),
            model: request.model_ref.clone(),
            window: window as u64,
            compact_at: compact_at as u64,
            used,
            measured: false,
            parts: parts_of(chars, used),
            tools: request.tools.len(),
            messages: request.messages.len(),
            last: None,
            cost: None,
            total: TokenTotals::default(),
            at: Utc::now(),
        }
    }

    /// The answer's usage: the provider's count of the prompt replaces the estimate when it gave one.
    pub fn answered(&mut self, usage: &Usage) {
        if usage.input_tokens > 0 {
            self.used = usage.input_tokens;
            self.measured = true;
            split(&mut self.parts, self.used);
        }
        self.last = Some(RequestTokens { input: usage.input_tokens, cached: usage.cache_read_tokens, written: usage.cache_write_tokens, output: usage.output_tokens, reasoning: usage.reasoning_tokens });
        self.at = Utc::now();
    }
}

impl Agent {
    /// The view of a request of a turn that is about to go, and its detail (`head`: the summary messages it starts with).
    pub(super) fn context_of(&self, session_id: &str, request: &ModelRequest, (system, origin): (&SystemText, &Origin), head: usize, window: usize) -> (ContextUsage, ContextDetail) {
        // The sentence that names the mark goes into the system text when the request is sent (`marked`): counted here.
        let mut system = system.clone();
        system.push("mark", &super::note_mark::system_line_stand_in());
        let view = ContextUsage::counted(session_id, &system, request, head, window, self.compaction_for(&request.model_ref).compact_at(window));
        let available = self.tools_for(session_id);
        let input = context_detail::Input { system: &system, tools: &request.tools, messages: &request.messages, head, origin, available: &available, clean: &|text| self.redacted(text) };
        (view, context_detail::build(&input).with_leave(&self.own_left_out(session_id)))
    }

    /// The counted view alone, for a request whose detail nobody reads (a side question): the same count, the mark's sentence included.
    pub(super) fn view_of(&self, session_id: &str, request: &ModelRequest, system: &SystemText, head: usize, window: usize) -> ContextUsage {
        let mut system = system.clone();
        system.push("mark", &super::note_mark::system_line_stand_in());
        ContextUsage::counted(session_id, &system, request, head, window, self.compaction_for(&request.model_ref).compact_at(window))
    }

    /// The answer came: the view is completed, the conversation's totals grow (saved with the meta at the end of the turn), the
    /// view is kept and sent.
    pub(super) async fn context_answered(&self, state: &SessionState, (mut view, detail): (ContextUsage, ContextDetail), usage: &Usage, charge: Option<super::spend::Charge>) {
        view.answered(usage);
        view.total = {
            let mut meta = state.meta.lock().await;
            let totals = meta.tokens.get_or_insert_with(TokenTotals::default);
            totals.add(usage);
            if let Some(charge) = &charge {
                totals.add_charge(charge.micro, &charge.currency);
            }
            totals.clone()
        };
        view.cost = charge;
        *state.context.lock().unwrap() = Some((view.clone(), detail));
        let _ = self.events.send(AgentEvent::ContextUsage { session_id: view.session_id.clone(), usage: Box::new(view) });
    }

    /// `GET /api/sessions/:id/context` (context.md section 2): the view of the last request, or an estimate of the next one.
    pub async fn context_usage(&self, session_id: &str) -> anyhow::Result<ContextUsage> {
        Ok(self.context_with_detail(session_id).await?.0)
    }

    /// `context_usage` with its detail (context.md section 8).
    pub async fn context_with_detail(&self, session_id: &str) -> anyhow::Result<(ContextUsage, ContextDetail)> {
        let state = self.state(session_id).await?;
        let total = state.meta.lock().await.tokens.clone().unwrap_or_default();
        let kept = state.context.lock().unwrap().clone();
        if let Some((mut kept, detail)) = kept {
            kept.total = total;
            let detail = detail.with_tokens(&kept.parts);
            return Ok((kept, detail));
        }
        let (config, system, tools) = self.next_fixed(session_id, &state).await;
        let (mut messages, head, mut origin) = self.next_history(&state, &config.model_ref, config.context_tokens).await;
        self.drop_left_out_memories(session_id, &mut messages, &mut origin.index);
        let request = ModelRequest { model_ref: config.model_ref, system: system.to_string(), messages, tools, options: Default::default(), layout: Default::default() };
        let (mut view, detail) = self.context_of(session_id, &request, (&system, &origin), head, config.context_tokens);
        view.total = total;
        let detail = detail.with_tokens(&view.parts);
        Ok((view, detail))
    }

    /// The configuration, the system text and the tools the next request would have, as far as they are known without a turn: those
    /// of the session's model and folder, with no user message (no memory recall). Nothing is changed: the config is read as an
    /// estimate, so its source writes nothing.
    pub(super) async fn next_fixed(&self, session_id: &str, state: &SessionState) -> (super::AgentConfig, SystemText, Vec<ToolSpec>) {
        let turn = super::TurnContext { estimate: true, ..self.turn_context(session_id, state, "").await };
        let mut config = (self.config)(turn);
        self.apply_job(session_id, &mut config);
        self.chosen_model(state, &mut config).await;
        config.session_prompt.push_folder(&self.project_block(state).await);
        let (planning, approved) = self.current_plan(state).await;
        let system = super::system_text::system_of(&config, planning, approved.as_ref());
        let hint = super::declare::hint_of(&state.messages.lock().await);
        let tools = self.request_tools(session_id, &hint, config.context_tokens);
        (config, system, tools)
    }

    /// The model and window of the conversation's own choice, without the notices of a turn (`apply_choice`).
    async fn chosen_model(&self, state: &SessionState, config: &mut super::AgentConfig) {
        let (origin, chosen) = {
            let meta = state.meta.lock().await;
            (meta.origin, meta.model.clone())
        };
        let Some(choice) = chosen.filter(|_| origin != SessionOrigin::Subagent) else { return };
        match self.children.usable_models().map(|ask| ask(&choice)) {
            None => config.model_ref = choice,
            Some(Ok(info)) => {
                config.model_ref = choice;
                config.context_tokens = info.context_tokens;
            }
            Some(Err(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ToolCall;
    use serde_json::json;

    #[test]
    fn each_message_goes_to_its_part() {
        let call = ToolCall { id: "c".into(), name: "shell".into(), input: json!({"command": "ls"}) };
        let mut thinking = Message::assistant("I will look.", vec![call.clone()]);
        thinking.provider_state = Some(json!([{"type": "thinking", "thinking": "hm", "signature": "s"}]));
        let messages = vec![
            Message::user("Conversation so far (summary of the first 8 messages):\nS"),
            Message::user("build it"),
            thinking,
            Message::tool_result(&call, "a b c", false),
            Message::user("[note from the daemon]").with_via(Via::Note),
            Message::user("[Agent \"x\" done in 2 s]").with_via(Via::Agent),
        ];
        let tools = [ToolSpec { name: "shell".into(), description: "d".into(), input_schema: json!({}) }];
        let c = part_chars("SYS", &tools, &messages, 1);
        assert_eq!(c[0], 3);
        assert_eq!(c[1], spec_chars(&tools[0]) as u64);
        assert_eq!(c[2], (messages[0].content.len() + FRAMING) as u64, "the summary");
        assert_eq!(c[3], ("build it".len() + FRAMING + "I will look.".len() + FRAMING) as u64, "the owner's words and the assistant's text");
        assert_eq!(c[4], ("shell".len() + json!({"command": "ls"}).to_string().len() + FRAMING + "a b c".len() + FRAMING) as u64, "the call and its result");
        assert_eq!(c[5], reasoning_chars(&messages[2]) as u64);
        assert_eq!(c[6], ("[note from the daemon]".len() + "[Agent \"x\" done in 2 s]".len() + 2 * FRAMING) as u64, "a note and a report");
        // Every character of the estimate is in one part.
        let total: usize = messages.iter().map(crate::context::message_chars).sum::<usize>() + 3 + spec_chars(&tools[0]);
        assert_eq!(c.iter().sum::<u64>(), total as u64);
    }

    #[test]
    fn a_measured_count_is_split_by_the_characters_and_adds_up() {
        let parts = parts_of([300, 600, 0, 100, 1, 0, 0], 1_000);
        assert_eq!(parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["system", "tools", "messages", "toolIo"], "a part with nothing is left out");
        assert_eq!(parts.iter().map(|p| p.tokens).sum::<u64>(), 1_000, "the parts add up to what was used");
        assert_eq!((parts[0].tokens, parts[2].tokens, parts[3].tokens), (299, 99, 0), "each its share, rounded down");
        assert_eq!(parts[1].tokens, 599 + 3, "the rounding goes to the largest part");
        assert_eq!(estimate(&[300, 600, 0, 100, 1, 0, 0]), 334, "chars over three, rounded up");
    }

    #[test]
    fn the_answer_replaces_the_estimate_with_the_providers_count() {
        let request = ModelRequest { model_ref: "p::m".into(), system: "s".repeat(3_000), messages: vec![Message::user("hi")], tools: vec![], options: Default::default(), layout: Default::default() };
        let mut view = ContextUsage::of_request("s1", &request, 0, 200_000, 160_000);
        assert_eq!((view.measured, view.used, view.window, view.compact_at, view.messages), (false, estimate(&[3_000, 0, 0, 18, 0, 0, 0]), 200_000, 160_000, 1));
        view.answered(&Usage { input_tokens: 820, cache_read_tokens: 800, output_tokens: 12, reasoning_tokens: 5, ..Default::default() });
        assert!(view.measured);
        assert_eq!(view.used, 820);
        assert_eq!(view.parts.iter().map(|p| p.tokens).sum::<u64>(), 820);
        assert_eq!(view.last, Some(RequestTokens { input: 820, cached: 800, written: 0, output: 12, reasoning: 5 }));
        // A provider that counts nothing leaves the estimate.
        let mut quiet = ContextUsage::of_request("s1", &request, 0, 0, 0);
        let before = quiet.used;
        quiet.answered(&Usage::default());
        assert_eq!((quiet.measured, quiet.used), (false, before));
        let v = serde_json::to_value(&view).unwrap();
        assert_eq!((v["sessionId"].as_str(), v["compactAt"].as_u64(), v["parts"][0]["id"].as_str()), (Some("s1"), Some(160_000), Some("system")));
    }
}
