//! The reader of Claude Code's transcripts (import.md section 1): `~/.claude/projects/<folder>/<session>.jsonl`, one JSON object a
//! line. A pure function over a reader: entries go to the callback as they are read, never collected.

use std::collections::HashMap;
use std::io::BufRead;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::lines::{read_line, Line};
use super::model::{compact, Entry, Part, Role, Summary};

/// A line over this is dropped and counted (an image inline is megabytes).
pub const MAX_LINE: usize = 8 * 1024 * 1024;
/// The names of the tool calls that wait for their result.
const PENDING_CALLS: usize = 2000;

fn time_of(record: &Value) -> Option<DateTime<Utc>> {
    record.get("timestamp").and_then(Value::as_str).and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc))
}

/// The text of a `tool_result`: a string, or blocks of which the text ones count.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| match b.get("type").and_then(Value::as_str) {
                Some("text") => b.get("text").and_then(Value::as_str).map(str::to_string),
                Some("image") => Some("[image]".to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => compact(other),
    }
}

/// Read a transcript. `sink` gets each entry in order; the summary says what else was found and what was skipped.
pub fn parse_claude<R: BufRead>(mut reader: R, sink: &mut dyn FnMut(Entry)) -> Summary {
    let mut summary = Summary::default();
    let mut names: HashMap<String, String> = HashMap::new();
    loop {
        let line = match read_line(&mut reader, MAX_LINE) {
            Ok(Line::Text(t)) => t,
            Ok(Line::TooLong) => {
                summary.lines += 1;
                summary.bad_lines += 1;
                continue;
            }
            Ok(Line::Eof) => break,
            Err(_) => {
                summary.bad_lines += 1;
                break;
            }
        };
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        summary.lines += 1;
        let Ok(record) = serde_json::from_slice::<Value>(&line) else {
            summary.bad_lines += 1;
            continue;
        };
        let Some(kind) = record.get("type").and_then(Value::as_str) else {
            summary.bad_lines += 1;
            continue;
        };
        summary.recognized = true;
        match kind {
            "ai-title" => {
                if let Some(t) = record.get("aiTitle").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                    summary.title = Some(t.trim().to_string());
                }
            }
            "user" | "assistant" => {
                if record.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                    summary.subagent = true;
                    continue;
                }
                if record.get("isMeta").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let Some(content) = record.pointer("/message/content") else {
                    summary.bad_lines += 1;
                    continue;
                };
                if summary.folder.is_none() {
                    summary.folder = record.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
                }
                let at = time_of(&record);
                summary.touch(at);
                let role = if kind == "user" { Role::User } else { Role::Assistant };
                let mut emit = |role: Role, part: Part| {
                    summary.entries += 1;
                    sink(Entry { role, part, at });
                };
                match content {
                    Value::String(text) => emit(role, Part::Text(text.clone())),
                    Value::Array(blocks) => {
                        for block in blocks {
                            match block.get("type").and_then(Value::as_str) {
                                Some("text") => {
                                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                                        emit(role, Part::Text(t.to_string()));
                                    }
                                }
                                Some("tool_use") => {
                                    let name = block.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
                                    if let Some(id) = block.get("id").and_then(Value::as_str) {
                                        if names.len() >= PENDING_CALLS {
                                            names.clear();
                                        }
                                        names.insert(id.to_string(), name.clone());
                                    }
                                    emit(Role::Assistant, Part::ToolCall { name, input: compact(block.get("input").unwrap_or(&Value::Null)) });
                                }
                                Some("tool_result") => {
                                    let name = block.get("tool_use_id").and_then(Value::as_str).and_then(|id| names.get(id)).cloned().unwrap_or_else(|| "?".into());
                                    let is_error = block.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                                    emit(Role::User, Part::ToolResult { name, text: result_text(block.get("content").unwrap_or(&Value::Null)), is_error });
                                }
                                Some("image") => emit(role, Part::Image),
                                _ => {}
                            }
                        }
                    }
                    _ => {
                        summary.bad_lines += 1;
                    }
                }
            }
            _ => {}
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::import::testing::{CLAUDE_BROKEN as BROKEN, CLAUDE_OK as OK};

    fn read(text: &str) -> (Vec<Entry>, Summary) {
        let mut entries = Vec::new();
        let summary = parse_claude(text.as_bytes(), &mut |e| entries.push(e));
        (entries, summary)
    }

    #[test]
    fn a_session_with_text_tools_an_image_and_noise_is_read() {
        let (entries, s) = read(OK);
        assert_eq!((s.bad_lines, s.recognized, s.subagent), (0, true, true), "the subagent record is noted and skipped");
        assert_eq!(s.title.as_deref(), Some("Fix the build"));
        assert_eq!(s.folder.as_deref(), Some("/home/me/code/app"));
        assert_eq!(s.started.unwrap().to_rfc3339(), "2026-11-10T09:00:00+00:00");
        assert_eq!(s.updated.unwrap().to_rfc3339(), "2026-11-10T09:05:00+00:00");
        let parts: Vec<(Role, &Part)> = entries.iter().map(|e| (e.role, &e.part)).collect();
        assert_eq!(parts[0], (Role::User, &Part::Text("Why does the build fail?".into())));
        assert_eq!(parts[1], (Role::Assistant, &Part::Text("Let me look.".into())));
        assert_eq!(parts[2], (Role::Assistant, &Part::ToolCall { name: "Bash".into(), input: r#"{"command":"cargo build"}"#.into() }));
        assert_eq!(parts[3], (Role::User, &Part::ToolResult { name: "Bash".into(), text: "error[E0432]: unresolved import".into(), is_error: true }));
        assert_eq!(parts[5], (Role::User, &Part::ToolResult { name: "Read".into(), text: "line 1\nline 2".into(), is_error: false }), "blocks of text are joined");
        assert!(parts.contains(&(Role::User, &Part::Image)));
        assert!(!entries.iter().any(|e| matches!(&e.part, Part::Text(t) if t.contains("thinking") || t.contains("SIDECHAIN") || t.contains("meta note"))), "thinking, subagent and meta records are dropped");
        assert_eq!(s.entries, entries.len());
    }

    #[test]
    fn bad_lines_are_skipped_and_counted_and_a_truncated_last_line_is_one_of_them() {
        let (entries, s) = read(BROKEN);
        assert_eq!(entries.len(), 2, "the two good records");
        assert_eq!(s.bad_lines, 4, "not JSON, an object without a type, a message record without a message, the truncated line");
        assert!(s.recognized);
    }

    #[test]
    fn a_file_of_nothing_known_is_not_a_session_and_a_huge_line_is_one_bad_line() {
        let (entries, s) = read("hello\n{\"a\":1}\n[1,2]\n");
        assert_eq!((entries.len(), s.lines, s.bad_lines, s.recognized), (0, 3, 3, false));
        let huge = format!("{}\n{}\n", "x".repeat(MAX_LINE + 5), r#"{"type":"user","message":{"role":"user","content":"after"},"timestamp":"2026-11-10T09:00:00Z"}"#);
        let (entries, s) = read(&huge);
        assert_eq!((entries.len(), s.bad_lines), (1, 1), "the line after it is read");
        assert_eq!(read("").1, Summary::default());
    }
}
