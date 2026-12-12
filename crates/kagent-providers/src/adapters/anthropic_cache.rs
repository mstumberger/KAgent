//! The cache markers of an anthropic-messages body (context.md section 6.2), for a provider whose `caching` is `anthropic`.
//! Facts: plans/facts-anthropic-caching.md (from the API's documentation, not recorded). The cache is a prefix match over
//! `tools`, `system`, `messages`; a marker (`cache_control: {"type": "ephemeral"}`) writes an entry for the prefix up to its block
//! and looks back at most 20 positions for an earlier entry to read.

use serde_json::{json, Value};

/// At most this many markers in a request (the API's limit).
pub const MAX_MARKERS: usize = 4;
/// An intermediate marker after this many positions since the previous request's end.
pub const GAP: usize = 15;
/// At most this many intermediate markers (system + last + these stay within `MAX_MARKERS`).
const MAX_INTERMEDIATE: usize = 2;

pub fn marker() -> Value {
    json!({"type": "ephemeral"})
}

/// `system` as an array of text blocks (block 1 static, block 2 the session's; an empty block is left out), the marker on the last.
pub fn system_blocks(fixed: &str, session: &str) -> Option<Value> {
    let mut blocks: Vec<Value> = [fixed, session].iter().filter(|t| !t.is_empty()).map(|t| json!({"type": "text", "text": t})).collect();
    let last = blocks.last_mut()?;
    last["cache_control"] = marker();
    Some(Value::Array(blocks))
}

/// A block a marker may stand on: text, image, tool_use, tool_result, document; never a thinking block.
fn markable(block: &Value) -> bool {
    matches!(block.get("type").and_then(Value::as_str), Some("text" | "image" | "tool_use" | "tool_result" | "document"))
}

/// Put the markers on `msgs` (the body's messages): one on the last markable block of the last message (walking back when the
/// last block cannot take one), and, when more than `GAP` positions were appended after `previous_end` (the index in `msgs` of
/// the previous request's last message), one about every `GAP` positions after it, on a block of a user message only.
pub fn mark_messages(msgs: &mut [Value], previous_end: Option<usize>) {
    let Some(last) = last_markable(msgs) else { return };
    if let Some(prev) = previous_end.filter(|p| *p < last.0) {
        for (m, b) in intermediate(msgs, prev, last) {
            msgs[m]["content"][b]["cache_control"] = marker();
        }
    }
    msgs[last.0]["content"][last.1]["cache_control"] = marker();
}

/// The last block of the request that may take a marker: (message, block).
fn last_markable(msgs: &[Value]) -> Option<(usize, usize)> {
    msgs.iter().enumerate().rev().find_map(|(m, msg)| msg["content"].as_array().and_then(|blocks| blocks.iter().rposition(markable).map(|b| (m, b))))
}

/// The intermediate places after `prev` and before `last`: the blocks of the messages after `prev` are counted in positions (a run
/// of `tool_use` blocks is one, a run of `tool_result` blocks is one, any other block is one); at each multiple of `GAP` the latest
/// user block counted so far (text or tool_result) takes a marker, when the rest to `last` is more than `GAP`.
fn intermediate(msgs: &[Value], prev: usize, last: (usize, usize)) -> Vec<(usize, usize)> {
    // (position, message, block, a user block that can take a marker)
    let mut counted: Vec<(usize, usize, usize, bool)> = Vec::new();
    let mut position = 0usize;
    for (m, msg) in msgs.iter().enumerate().skip(prev + 1) {
        let user = msg["role"] == "user";
        let mut run: Option<&str> = None;
        for (b, block) in msg["content"].as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate() {
            let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
            let joins = matches!(kind, "tool_use" | "tool_result") && run == Some(kind);
            if !joins {
                position += 1;
            }
            run = Some(kind);
            counted.push((position, m, b, user && matches!(kind, "text" | "tool_result")));
            if (m, b) == last {
                break;
            }
        }
    }
    let total = counted.last().map_or(0, |c| c.0);
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut from = 0usize;
    while out.len() < MAX_INTERMEDIATE && total - from > GAP {
        let place = counted.iter().rev().find(|c| c.3 && c.0 > from && c.0 <= from + GAP && (c.1, c.2) != last);
        match place {
            Some(&(p, m, b, _)) => {
                out.push((m, b));
                from = p;
            }
            None => break,
        }
    }
    out
}

/// The number of markers in a body (tests and the guard).
pub fn count_markers(v: &Value) -> usize {
    match v {
        Value::Object(map) => usize::from(map.contains_key("cache_control")) + map.values().map(count_markers).sum::<usize>(),
        Value::Array(items) => items.iter().map(count_markers).sum(),
        _ => 0,
    }
}

/// The body without its markers (the guard compares the rest byte for byte).
pub fn strip_markers(v: &mut Value) {
    match v {
        Value::Object(map) => {
            map.remove("cache_control");
            map.values_mut().for_each(strip_markers);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_markers),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_text(t: &str) -> Value {
        json!({"role": "user", "content": [{"type": "text", "text": t}]})
    }
    fn assistant_calls(n: usize) -> Value {
        let blocks: Vec<Value> = (0..n).map(|i| json!({"type": "tool_use", "id": format!("c{i}"), "name": "t", "input": {}})).collect();
        json!({"role": "assistant", "content": blocks})
    }
    fn results(n: usize) -> Value {
        let blocks: Vec<Value> = (0..n).map(|i| json!({"type": "tool_result", "tool_use_id": format!("c{i}"), "content": "ok"})).collect();
        json!({"role": "user", "content": blocks})
    }

    /// A conversation of `steps` tool rounds after one owner message: 2 positions a round (a run of calls, a run of results).
    fn rounds(steps: usize) -> Vec<Value> {
        let mut msgs = vec![user_text("start")];
        for _ in 0..steps {
            msgs.push(assistant_calls(3));
            msgs.push(results(3));
        }
        msgs
    }

    fn marked(msgs: &[Value]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (m, msg) in msgs.iter().enumerate() {
            for (b, block) in msg["content"].as_array().unwrap().iter().enumerate() {
                if block.get("cache_control").is_some() {
                    out.push((m, b));
                }
            }
        }
        out
    }

    #[test]
    fn the_last_block_of_the_last_message_takes_the_moving_marker() {
        let mut msgs = rounds(2);
        mark_messages(&mut msgs, Some(2));
        assert_eq!(marked(&msgs), vec![(4, 2)], "one marker, on the last tool_result");
    }

    #[test]
    fn a_thinking_block_never_takes_a_marker() {
        let mut msgs = vec![user_text("q"), json!({"role": "assistant", "content": [{"type": "text", "text": "a"}, {"type": "thinking", "thinking": "t", "signature": "s"}]})];
        mark_messages(&mut msgs, None);
        assert_eq!(marked(&msgs), vec![(1, 0)], "the text before the thinking block");
    }

    #[test]
    fn more_than_15_positions_since_the_previous_end_get_an_intermediate_marker_on_a_user_block() {
        // 10 rounds after message 0: 20 positions.
        let mut msgs = rounds(10);
        mark_messages(&mut msgs, Some(0));
        let places = marked(&msgs);
        assert_eq!(places.len(), 2, "{places:?}");
        let (m, _) = places[0];
        assert_eq!(msgs[m]["role"], "user", "never on an assistant message");
        // Positions 1..=15 after message 0: the results of round 7 are at position 14 (message 14).
        assert_eq!(m, 14);
        // 7 rounds: 14 positions, under the gap: only the moving marker.
        let mut short = rounds(7);
        mark_messages(&mut short, Some(0));
        assert_eq!(marked(&short).len(), 1);
    }

    #[test]
    fn never_more_than_four_markers_over_many_shapes() {
        for steps in [0usize, 1, 7, 8, 9, 15, 16, 30, 60, 200] {
            for prev in [None, Some(0), Some(1), Some(3)] {
                let mut msgs = rounds(steps);
                let len = msgs.len();
                mark_messages(&mut msgs, prev.filter(|p| *p < len));
                let system = system_blocks("static", "session").unwrap();
                let body = json!({"system": system, "messages": msgs});
                let n = count_markers(&body);
                assert!((1..=MAX_MARKERS).contains(&n), "{steps} rounds, previous end {prev:?}: {n} markers");
            }
        }
    }

    #[test]
    fn the_system_array_leaves_out_an_empty_block_and_marks_the_last() {
        assert_eq!(system_blocks("a", "b").unwrap(), json!([{"type": "text", "text": "a"}, {"type": "text", "text": "b", "cache_control": {"type": "ephemeral"}}]));
        assert_eq!(system_blocks("a", "").unwrap(), json!([{"type": "text", "text": "a", "cache_control": {"type": "ephemeral"}}]));
        assert!(system_blocks("", "").is_none());
    }

    mod body {
        use super::super::*;
        use crate::adapters::anthropic::{build_body, BodyParams};
        use crate::config::Caching;
        use crate::rules::ModelConfig;
        use kagent_core::model::{ModelOptions, RequestLayout};
        use kagent_core::protocol::{Message, ToolCall};
        use kagent_core::tool::ToolSpec;

        fn history() -> Vec<Message> {
            let call = ToolCall { id: "t1".into(), name: "sys".into(), input: json!({"a": 1}) };
            let mut answered = Message::assistant("let me check", vec![call.clone()]);
            answered.provider_state = Some(json!([{"type": "thinking", "thinking": "hm", "signature": "sig"}]));
            vec![Message::user("hi"), answered, Message::tool_result(&call, "done", false)]
        }

        fn body(caching: Caching, layout: RequestLayout, messages: &[Message]) -> Value {
            let tools = vec![ToolSpec { name: "sys".into(), description: "d".into(), input_schema: json!({"type": "object"}) }];
            let (options, config) = (ModelOptions::default(), ModelConfig::default());
            build_body(&BodyParams { model_id: "claude-x", system: "STATIC\nSESSION\n", messages, tools: &tools, options: &options, config: &config, caching, layout, anthropic_api: false })
        }

        // The shapes below are from documentation, not recorded (plans/facts-anthropic-caching.md).
        #[test]
        fn with_anthropic_the_system_is_two_blocks_and_the_markers_stand_on_its_end_and_on_the_last_block() {
            let layout = RequestLayout { system_static: "STATIC\n".len(), previous_end: Some(0) };
            let b = body(Caching::Anthropic, layout, &history());
            assert_eq!(b["system"], json!([{"type": "text", "text": "STATIC\n"}, {"type": "text", "text": "SESSION\n", "cache_control": {"type": "ephemeral"}}]));
            assert_eq!(b["messages"][2]["content"][0]["cache_control"], json!({"type": "ephemeral"}), "the last block of the last message");
            assert_eq!(b["messages"][1]["content"][0]["type"], "thinking");
            assert!(b["messages"][1]["content"][0].get("cache_control").is_none(), "the replayed thinking block is left as it was");
            assert_eq!(count_markers(&b), 2);
            assert!(b["tools"][0].get("cache_control").is_none(), "the system marker caches the tools too");
            // One block when the session's part is empty.
            let one = body(Caching::Anthropic, RequestLayout::default(), &history());
            assert_eq!(one["system"].as_array().map(Vec::len), Some(1));
        }

        #[test]
        fn with_auto_and_off_nothing_is_marked_and_the_system_stays_a_string() {
            for caching in [Caching::Auto, Caching::Off] {
                let b = body(caching, RequestLayout { system_static: 7, previous_end: Some(0) }, &history());
                assert_eq!(b["system"], "STATIC\nSESSION\n");
                assert_eq!(count_markers(&b), 0, "{caching:?}");
                assert!(!b.to_string().contains("cache_control"));
            }
        }

        #[test]
        fn a_long_tool_loop_since_the_previous_end_gets_an_intermediate_marker_and_never_more_than_four() {
            let mut messages = vec![Message::user("start")];
            for i in 0..20 {
                let calls: Vec<ToolCall> = (0..2).map(|j| ToolCall { id: format!("c{i}_{j}"), name: "sys".into(), input: json!({}) }).collect();
                messages.push(Message::assistant("", calls.clone()));
                for c in &calls {
                    messages.push(Message::tool_result(c, "ok", false));
                }
            }
            for prev in [None, Some(0), Some(3), Some(30), Some(messages.len() - 1)] {
                let b = body(Caching::Anthropic, RequestLayout { system_static: 7, previous_end: prev }, &messages);
                let n = count_markers(&b);
                assert!(n <= MAX_MARKERS, "{prev:?}: {n}");
                if prev == Some(0) {
                    assert_eq!(n, 4, "40 positions since the previous end: the system, two intermediate and the last");
                }
            }
        }

        #[test]
        fn the_tools_serialize_with_a_fixed_key_order() {
            // The same schema built in two insertion orders: the bytes must be the same (serde_json without `preserve_order`).
            let mut a = serde_json::Map::new();
            a.insert("type".into(), json!("object"));
            a.insert("properties".into(), json!({"path": {"type": "string"}, "limit": {"type": "integer"}}));
            a.insert("required".into(), json!(["path"]));
            let mut b = serde_json::Map::new();
            b.insert("required".into(), json!(["path"]));
            b.insert("properties".into(), json!({"limit": {"type": "integer"}, "path": {"type": "string"}}));
            b.insert("type".into(), json!("object"));
            let spec = |schema: serde_json::Map<String, Value>| vec![ToolSpec { name: "read".into(), description: "d".into(), input_schema: Value::Object(schema) }];
            let (options, config, messages) = (ModelOptions::default(), ModelConfig::default(), vec![Message::user("hi")]);
            let render = |tools: &[ToolSpec]| build_body(&BodyParams { model_id: "m", system: "s", messages: &messages, tools, options: &options, config: &config, caching: Caching::Anthropic, layout: RequestLayout::default(), anthropic_api: false })["tools"].to_string();
            assert_eq!(render(&spec(a)), render(&spec(b)));
        }
    }

    #[test]
    fn stripping_the_markers_leaves_the_rest() {
        let mut msgs = rounds(10);
        let plain = json!({"messages": msgs.clone()});
        mark_messages(&mut msgs, Some(0));
        let mut body = json!({"messages": msgs});
        assert!(count_markers(&body) > 0);
        strip_markers(&mut body);
        assert_eq!(body, plain);
    }
}
