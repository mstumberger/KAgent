//! A model whose window cannot take a request is not asked, so it is not loaded either (resources.md section 1). The estimate is of
//! the SMALLEST request: system text, declared tools, and the owner's last message with what came after it. It is made at four
//! characters a token, so it errs low: a request that might fit is sent.

use std::collections::VecDeque;

use super::routes::RouteStep;
use super::{Agent, AgentConfig};
use crate::context::{budget_tools, spec_chars};
use crate::protocol::{AgentEvent, Message};
use crate::tool::ToolSpec;

const CHARS_PER_TOKEN: usize = 4;

fn chars_of(m: &Message) -> usize {
    m.content.len() + m.tool_calls.iter().map(|c| c.name.len() + c.input.to_string().len()).sum::<usize>()
}

/// The tools that fit `window` next to the system text and the last message (the existing small-window rule first, then none), or
/// the tokens the request needs without any tool when even that is too much.
pub fn fit(system_chars: usize, stored: &[Message], tools: Vec<ToolSpec>, window: usize, hint: &str) -> Result<Vec<ToolSpec>, usize> {
    let from = stored.iter().rposition(Message::is_user_turn).unwrap_or(0);
    let base = system_chars + stored[from..].iter().map(chars_of).sum::<usize>();
    let need = base.div_ceil(CHARS_PER_TOKEN);
    if need > window {
        // Said with the tools the request would have carried: what the conversation needs.
        return Err((base + tools.iter().map(spec_chars).sum::<usize>()).div_ceil(CHARS_PER_TOKEN));
    }
    let room = window - need;
    let fits = |t: &[ToolSpec]| t.iter().map(spec_chars).sum::<usize>() <= room * CHARS_PER_TOKEN;
    if fits(&tools) {
        return Ok(tools);
    }
    // `budget_tools` counts three characters a token: asked for the same number of characters as `fits` allows.
    let fewer = budget_tools(tools, room * CHARS_PER_TOKEN / crate::context::CHARS_PER_TOKEN, 1.0, hint);
    Ok(if room > 0 && fits(&fewer) { fewer } else { Vec::new() })
}

/// The model part of a model ref.
pub fn name_of(model_ref: &str) -> &str {
    model_ref.split_once("::").map_or(model_ref, |(_, m)| m)
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The sentence of resources.md section 1.
pub fn too_small_text(model_ref: &str, window: usize, need: usize, next: Option<&str>) -> String {
    let need = if need >= 100 { need / 100 * 100 } else { need };
    let answering = next.map(|n| format!(" Answering with {}.", name_of(n))).unwrap_or_default();
    format!("{} has a context of {} tokens and this conversation needs at least {}.{answering} Raise its context, or start a new conversation.", name_of(model_ref), thousands(window), thousands(need))
}

/// `(needed, window)` of llama.cpp's full-window answer: `request (N tokens) exceeds the available context size (M tokens)`.
pub fn full_window_numbers(error: &str) -> Option<(usize, usize)> {
    let number = |text: &str, after: &str| text.split_once(after)?.1.split(' ').next()?.parse().ok();
    let tail = error.split_once("request (")?.1;
    let need = tail.split(' ').next()?.parse().ok()?;
    Some((need, number(tail, "exceeds the available context size (")?))
}

pub(crate) fn full_window_text(model_ref: &str, error: &str, next: Option<&str>) -> Option<String> {
    full_window_numbers(error).map(|(need, window)| too_small_text(model_ref, window, need, next))
}

impl Agent {
    /// The model cannot take this request: the turn goes on with the next model of the walk and the owner is told, or ends with the
    /// sentence. Not a failure of the provider: nothing is left out and no failing-provider toast opens.
    pub(crate) fn pass_small_model(&self, session_id: &str, config: &mut AgentConfig, walk: &mut VecDeque<RouteStep>, window: usize, need: usize) -> anyhow::Result<String> {
        let Some(next) = walk.pop_front() else {
            anyhow::bail!(too_small_text(&config.model_ref, window, need, None));
        };
        let said = too_small_text(&config.model_ref, window, need, Some(&next.model_ref));
        let _ = self.events.send(AgentEvent::keyed_notice("warn", said.clone(), format!("window:{}", config.model_ref)).in_session(session_id));
        config.model_ref = next.model_ref;
        config.context_tokens = next.context_tokens;
        config.options.max_output_tokens = next.max_output_tokens;
        self.level_for_fallback(config);
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, size: usize) -> ToolSpec {
        ToolSpec { name: name.into(), description: "d".repeat(size), input_schema: serde_json::json!({}) }
    }

    #[test]
    fn the_smallest_request_is_the_system_text_the_last_owner_message_and_the_tools_that_fit() {
        let old = Message::user("x".repeat(400_000));
        let last = Message::user("hi");
        let kept = fit(4_000, &[old.clone(), last.clone()], vec![tool("a", 100)], 4_096, "").unwrap();
        assert_eq!(kept.len(), 1, "what came before the last message is not part of the smallest request");
        assert!(fit(4_000, std::slice::from_ref(&last), vec![tool("a", 40_000)], 4_096, "").unwrap().is_empty(), "tools go down to none");
        let need = fit(24_000, &[last], vec![tool("a", 400)], 4_096, "").unwrap_err();
        assert!(need > 6_000 && need < 6_200, "{need}");
    }

    #[test]
    fn the_sentence_and_the_servers_numbers() {
        assert_eq!(
            too_small_text("custom::small-3b", 4_096, 6_108, Some("custom::big")),
            "small-3b has a context of 4,096 tokens and this conversation needs at least 6,100. Answering with big. Raise its context, or start a new conversation."
        );
        assert!(!too_small_text("m", 4_096, 6_108, None).contains("Answering"));
        let e = r#"provider error 400 Bad Request: {"error":{"message":"request (6108 tokens) exceeds the available context size (4096 tokens), try increasing it"}}"#;
        assert_eq!(full_window_numbers(e), Some((6_108, 4_096)));
        assert_eq!(full_window_numbers("429 quota"), None);
    }
}
