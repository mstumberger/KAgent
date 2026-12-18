//! agent-loop.md section H.4, LOCAL ONLY: `KAGENT_IT_SESSION=<an exported session file>` reads a real export (read-only) and runs
//! its owner turns through the rules of `unasked` (a bare acknowledgement, a vague question after a failure, a summary given
//! again). It prints counts and the SHAPES of what it finds, never a word of the file, and writes nothing. Without the variable
//! it is skipped with one line. The parser is also tested here on an invented export.

use kagent_core::protocol::{Message, ToolCall};
use kagent_core::unasked::{is_status_summary, judge, Unasked};

/// The messages of a `sessions` export: `**You...:** text`, `**KAgent...:** text`, `- tool \`name\` {input}` and its result line.
fn parse_export(text: &str) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let mut open: Option<(bool, String)> = None; // (is the owner, text so far)
    let mut last_call: Option<ToolCall> = None;
    let flush = |open: &mut Option<(bool, String)>, out: &mut Vec<Message>| {
        if let Some((owner, t)) = open.take() {
            out.push(if owner { Message::user(t.trim()) } else { Message::assistant(t.trim(), vec![]) });
        }
    };
    let body = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")).map_or(text, |(_, b)| b);
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("**You") {
            flush(&mut open, &mut out);
            open = rest.split_once(":** ").map(|(_, t)| (true, t.to_string()));
        } else if let Some(rest) = line.strip_prefix("**KAgent") {
            flush(&mut open, &mut out);
            open = rest.split_once(":** ").map(|(_, t)| (false, t.to_string()));
        } else if let Some(rest) = line.strip_prefix("- tool `") {
            flush(&mut open, &mut out);
            let (name, input) = rest.split_once('`').unwrap_or((rest, ""));
            let call = ToolCall { id: format!("c{}", out.len()), name: name.to_string(), input: serde_json::from_str(input.trim()).unwrap_or(serde_json::Value::Null) };
            out.push(Message::assistant("", vec![call.clone()]));
            last_call = Some(call);
        } else if let Some(rest) = line.strip_prefix("  - ") {
            let (failed, content) = match rest.strip_prefix("failed:") {
                Some(c) => (true, c),
                None => (false, rest.strip_prefix("->").unwrap_or(rest)),
            };
            if let Some(call) = last_call.take() {
                out.push(Message::tool_result(&call, content.trim(), failed));
            }
        } else if line.starts_with("# ") || line.starts_with("*Note") {
            flush(&mut open, &mut out);
        } else if let Some((_, t)) = open.as_mut() {
            t.push('\n');
            t.push_str(line);
        }
    }
    flush(&mut open, &mut out);
    out
}

#[derive(Default, Debug, PartialEq)]
struct Counts {
    owner_turns: usize,
    acknowledgements: usize,
    ack_after_question: usize,
    ack_refused: usize,
    ack_then_tool: usize,
    vague: usize,
    vague_after_failure: usize,
    vague_repeat: usize,
    vague_then_status_tool: usize,
    failed_tool_results: usize,
}

fn check(messages: &[Message]) -> Counts {
    let mut c = Counts { failed_tool_results: messages.iter().filter(|m| m.is_error).count(), ..Default::default() };
    for (i, m) in messages.iter().enumerate().filter(|(_, m)| m.is_user_turn()) {
        c.owner_turns += 1;
        // What the assistant did after these words: the tool calls before the next owner turn.
        let after = messages[i + 1..].iter().take_while(|n| !n.is_user_turn());
        let tools: Vec<&ToolCall> = after.flat_map(|n| n.tool_calls.iter()).collect();
        let before = &messages[..i];
        let ack = kagent_core::unasked::is_acknowledgement(&m.content);
        let vague = kagent_core::unasked::is_vague_question(&m.content);
        match judge(&m.content, before) {
            Some(Unasked::Acknowledgement) => {
                c.ack_refused += 1;
                c.ack_then_tool += usize::from(!tools.is_empty());
            }
            Some(Unasked::VagueAfterFailure { .. }) => {
                c.vague_after_failure += 1;
                c.vague_then_status_tool += usize::from(tools.iter().any(|t| is_status_summary(&t.name, &t.input)));
            }
            Some(Unasked::VagueRepeat) => {
                c.vague_repeat += 1;
                c.vague_then_status_tool += usize::from(tools.iter().any(|t| is_status_summary(&t.name, &t.input)));
            }
            // `judge` reads words only; `Stopped` comes from a pause after the owner's Stop (agent-loop.md H.2a), never from it.
            Some(Unasked::Stopped) | None => {}
        }
        c.acknowledgements += usize::from(ack);
        c.vague += usize::from(vague);
    }
    c.ack_after_question = c.acknowledgements - c.ack_refused;
    c
}

#[test]
fn a_real_export_through_the_rules_prints_counts_only() {
    let Ok(path) = std::env::var("KAGENT_IT_SESSION") else {
        println!("session_export_check: skipped (KAGENT_IT_SESSION is not set)");
        return;
    };
    let text = std::fs::read_to_string(&path).expect("KAGENT_IT_SESSION is not readable");
    let messages = parse_export(&text);
    assert!(!messages.is_empty(), "the file holds no turns in the export format");
    let c = check(&messages);
    println!("session_export_check: {c:?}");
    println!(
        "shapes: a bare acknowledgement followed by a tool call: {}; a vague question followed by a status summary: {} ({} of them right after a failure, {} a repeat)",
        c.ack_then_tool, c.vague_then_status_tool, c.vague_after_failure, c.vague_repeat
    );
}

/// The parser and the checks on an invented export (the head included).
#[test]
fn an_invented_export_is_parsed_and_counted() {
    let export = "---\ndate: 2026-03-05 10:30\nsession: \"x\"\n---\n\n# Fan\n\n**You (voice):** how loud is the fan?\n\n**KAgent (voice):** About 2100 rpm.\n\n**You (voice):** Ok.\n\n- tool `health` {}\n  - -> score 85\n\n**KAgent (voice):** All fine.\n\n**You (voice):** write hello to notes\n\n- tool `typer` {\"window\":\"notes\"}\n  - failed: no window\n\n**KAgent (voice):** Sorry.\n\n**You (voice):** So, what happened?\n\n- tool `health` {}\n  - -> score 85\n\n**KAgent (voice):** Same.\n";
    let messages = parse_export(export);
    assert_eq!(messages.iter().filter(|m| m.is_user_turn()).count(), 4);
    let c = check(&messages);
    assert_eq!(c, Counts { owner_turns: 4, acknowledgements: 1, ack_after_question: 0, ack_refused: 1, ack_then_tool: 1, vague: 1, vague_after_failure: 1, vague_repeat: 0, vague_then_status_tool: 1, failed_tool_results: 1 });
}
