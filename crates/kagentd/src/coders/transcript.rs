//! What the session index reads in one conversation file of Claude Code or Codex (coders.md section 7.1): the folder, the title, the
//! last time and whether it is a sub-agent's or a fork; and the last messages for `coder_sessions read`. Only windows of a file are
//! read, line by line, through a reader that never holds a line over its cap. The files' format is internal to the tools and changes
//! between versions: what is not understood is skipped. Everything read here is untrusted data.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, Utc};
use kagent_core::agent::children::CoderTool;
use serde_json::Value;

use crate::import::copilot::open_nofollow;
use crate::import::lines::{read_line, Line};
use crate::import::model::{Part, Role};

/// A window at each end of a file.
pub const EDGE: u64 = 256 << 10;
/// A line over this is skipped whole.
pub const MAX_LINE: usize = 1 << 20;

/// What a file says of its conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// The id the file says it is: Codex's in `session_meta`, Claude Code's `sessionId` of its newest line.
    pub id: Option<String>,
    pub cwd: Option<String>,
    pub custom: Option<String>,
    pub ai: Option<String>,
    pub first_prompt: Option<String>,
    pub last: Option<DateTime<Utc>>,
    /// Why it is not listed: a sub-agent's conversation, a fork.
    pub skip: Option<&'static str>,
    /// Codex: the session could write folders besides its own (`writable_roots` in its sandbox policy; field from the source, not in
    /// the facts file).
    pub extra_roots: bool,
    lines: usize,
}

impl Facts {
    /// The title: a custom one, else the tool's own, else the first real prompt.
    pub fn title(&self) -> Option<String> {
        self.custom.clone().or_else(|| self.ai.clone()).or_else(|| self.first_prompt.clone())
    }
}

/// Lines of `len` bytes from `from` (`from > 0`: the first, cut line is skipped), each parsed; a line that is no JSON is skipped.
pub fn each_line(path: &Path, from: u64, len: u64, mut f: impl FnMut(Value)) -> std::io::Result<()> {
    let mut file = open_nofollow(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut reader = std::io::BufReader::with_capacity(64 << 10, file.take(len));
    let mut first = from > 0;
    loop {
        match read_line(&mut reader, MAX_LINE)? {
            Line::Eof => return Ok(()),
            Line::TooLong => first = false,
            Line::Text(bytes) => {
                if std::mem::take(&mut first) {
                    continue;
                }
                if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                    f(v);
                }
            }
        }
    }
}

/// Read the head and the tail of a file into its facts.
pub fn facts_of(tool: CoderTool, path: &Path, size: u64) -> std::io::Result<Facts> {
    let mut facts = Facts::default();
    each_line(path, 0, EDGE, |v| observe(tool, &mut facts, &v))?;
    if size > EDGE {
        let from = size.saturating_sub(EDGE).max(EDGE);
        each_line(path, from, EDGE, |v| observe(tool, &mut facts, &v))?;
    }
    Ok(facts)
}

fn time_of(v: &Value) -> Option<DateTime<Utc>> {
    v.get("timestamp").and_then(Value::as_str).and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc))
}

/// A title: one line of at most 120 characters, its hidden characters visible (`U+XXXX`).
fn one_line(text: &str) -> Option<String> {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then(|| kagent_core::safety::shown(&line.chars().take(120).collect::<String>(), false))
}

/// Whether a value holds a non-empty `writable_roots` list anywhere.
fn writable_roots(v: &Value, depth: usize) -> bool {
    match v {
        Value::Object(map) => map.iter().any(|(k, x)| (k == "writable_roots" && x.as_array().is_some_and(|a| !a.is_empty())) || (depth < 6 && writable_roots(x, depth + 1))),
        Value::Array(items) => depth < 6 && items.iter().any(|x| writable_roots(x, depth + 1)),
        _ => false,
    }
}

/// Whether a user's text is a real prompt: not a slash command, a caveat, a command's output or the job text of KAgent.
fn real_prompt(text: &str) -> bool {
    const NOT: [&str; 10] = ["/", "Caveat:", "<command-name>", "<command-message>", "<command-args>", "<local-command-", "What the conversation", "Your job:", "<environment_context>", "<user_instructions>"];
    let t = text.trim_start();
    !t.is_empty() && !NOT.iter().any(|p| t.starts_with(p)) && !t.starts_with("# AGENTS.md")
}

/// The text of a message's content: a string, or the text blocks (`text`, `input_text`, `output_text`).
fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| matches!(b.get("type").and_then(Value::as_str), Some("text" | "input_text" | "output_text")))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn observe(tool: CoderTool, facts: &mut Facts, v: &Value) {
    let first = facts.lines == 0;
    facts.lines += 1;
    if let Some(t) = time_of(v) {
        facts.last = Some(facts.last.map_or(t, |l| l.max(t)));
    }
    let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
    let s = |key: &str| v.get(key).and_then(Value::as_str).and_then(one_line);
    match tool {
        CoderTool::Codex => {
            let payload = v.get("payload").unwrap_or(&Value::Null);
            if matches!(kind, "session_meta" | "turn_context") && writable_roots(payload, 0) {
                facts.extra_roots = true;
            }
            match kind {
                "session_meta" if first => {
                    facts.id = payload.get("id").and_then(Value::as_str).map(str::to_ascii_lowercase);
                    facts.cwd = payload.get("cwd").and_then(Value::as_str).map(str::to_string);
                    if payload.get("forked_from_id").is_some_and(|f| !f.is_null()) {
                        facts.skip = Some("a fork of another conversation");
                    } else if payload.get("source").is_some_and(Value::is_object) {
                        facts.skip = Some("a sub-agent's conversation");
                    }
                }
                "response_item" if payload.get("type").and_then(Value::as_str) == Some("message") && payload.get("role").and_then(Value::as_str) == Some("user") => {
                    let text = text_of(payload.get("content").unwrap_or(&Value::Null));
                    if facts.first_prompt.is_none() && real_prompt(&text) {
                        facts.first_prompt = one_line(&text);
                    }
                }
                "event_msg" if payload.get("type").and_then(Value::as_str) == Some("user_message") => {
                    let text = payload.get("message").and_then(Value::as_str).unwrap_or_default();
                    if facts.first_prompt.is_none() && real_prompt(text) {
                        facts.first_prompt = one_line(text);
                    }
                }
                _ => {}
            }
        }
        _ => {
            if facts.cwd.is_none() {
                facts.cwd = v.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
            }
            if let Some(id) = v.get("sessionId").and_then(Value::as_str) {
                facts.id = Some(id.to_ascii_lowercase());
            }
            match kind {
                "custom-title" => facts.custom = s("customTitle").or(facts.custom.take()),
                "ai-title" => facts.ai = s("aiTitle").or(facts.ai.take()),
                "user" => {
                    if v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                        if facts.first_prompt.is_none() && facts.skip.is_none() {
                            facts.skip = Some("a sub-agent's conversation");
                        }
                        return;
                    }
                    if v.get("isMeta").and_then(Value::as_bool) == Some(true) || facts.first_prompt.is_some() {
                        return;
                    }
                    let text = text_of(v.pointer("/message/content").unwrap_or(&Value::Null));
                    if real_prompt(&text) {
                        facts.first_prompt = one_line(&text);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The last messages of a conversation as Markdown, at most `max_chars` (the oldest are dropped first): user and assistant text and
/// the names of tool calls, from the last `EDGE` bytes. Results of tools are left out.
pub fn last_messages(tool: CoderTool, path: &Path, size: u64, max_chars: usize) -> std::io::Result<String> {
    let from = size.saturating_sub(EDGE);
    let mut kept: VecDeque<String> = VecDeque::new();
    let mut total = 0usize;
    let mut push = |item: String| {
        total += item.chars().count() + 2;
        kept.push_back(item);
        while total > max_chars && kept.len() > 1 {
            total -= kept.pop_front().map_or(0, |i| i.chars().count() + 2);
        }
    };
    match tool {
        CoderTool::Codex => each_line(path, from, EDGE, |v| {
            let payload = v.get("payload").unwrap_or(&Value::Null);
            if v.get("type").and_then(Value::as_str) != Some("response_item") {
                return;
            }
            match payload.get("type").and_then(Value::as_str) {
                Some("message") => {
                    let text = text_of(payload.get("content").unwrap_or(&Value::Null));
                    match payload.get("role").and_then(Value::as_str) {
                        Some("user") if real_prompt(&text) => push(format!("**User:** {}", text.trim())),
                        Some("assistant") if !text.trim().is_empty() => push(format!("**Assistant:** {}", text.trim())),
                        _ => {}
                    }
                }
                Some("function_call" | "custom_tool_call" | "local_shell_call") => push(format!("_(tool call: {})_", payload.get("name").and_then(Value::as_str).unwrap_or("shell"))),
                _ => {}
            }
        })?,
        _ => {
            let mut file = open_nofollow(path)?;
            file.seek(SeekFrom::Start(from))?;
            let mut reader = std::io::BufReader::with_capacity(64 << 10, file.take(EDGE));
            if from > 0 {
                // The first line of the window is cut: skipped.
                let _ = read_line(&mut reader, MAX_LINE)?;
            }
            crate::import::claude::parse_claude(&mut reader, &mut |e| match (e.role, e.part) {
                (Role::User, Part::Text(t)) if real_prompt(&t) => push(format!("**User:** {}", t.trim())),
                (Role::Assistant, Part::Text(t)) if !t.trim().is_empty() => push(format!("**Assistant:** {}", t.trim())),
                (_, Part::ToolCall { name, .. }) => push(format!("_(tool call: {name})_")),
                _ => {}
            });
        }
    }
    let text = kept.into_iter().collect::<Vec<_>>().join("\n\n");
    Ok(kagent_core::agent::children::cut(&text, max_chars).to_string())
}

#[cfg(test)]
#[path = "transcript_tests.rs"]
pub(crate) mod tests;
