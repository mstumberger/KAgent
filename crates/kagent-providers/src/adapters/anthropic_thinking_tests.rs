//! The rules of context.md section 6.6. Every shape here is from documentation, not recorded: the API reference bundled with Claude
//! Code 2.1.345 (`shared/model-migration.md`, `shared/prompt-caching.md`, `shared/preserved-thinking-migration*`).

use super::*;
use crate::adapters::anthropic::{build_body, build_body_bound, BodyParams, Reducer};
use crate::config::Caching;
use crate::rules::ModelConfig;
use crate::sse::SseEvent;
use kagent_core::model::{ModelOptions, RequestLayout};
use kagent_core::protocol::{Message, ToolCall};
use kagent_core::tool::ToolSpec;

fn tool(name: &str) -> ToolSpec {
    ToolSpec { name: name.into(), description: "d".into(), input_schema: json!({"type": "object"}) }
}

/// The body and the digest of a request to `model` on Anthropic's own API (or not).
fn render(model: &str, system: &str, tools: &[ToolSpec], messages: &[Message], anthropic_api: bool) -> (Value, Option<String>) {
    let (options, config) = (ModelOptions::default(), ModelConfig::default());
    build_body_bound(&BodyParams { model_id: model, system, messages, tools, options: &options, config: &config, caching: Caching::Anthropic, layout: RequestLayout::default(), anthropic_api })
}

/// The answer to a request whose digest was `digest`: one thinking block (`sig`), stored as the reducer stores it.
fn answered(text: &str, sig: &str, digest: Option<&str>) -> Message {
    let mut state = vec![json!({"type": "thinking", "thinking": "", "signature": sig})];
    if let Some(d) = digest {
        state.push(prefix_mark(d));
    }
    Message { provider_state: Some(Value::Array(state)), ..Message::assistant(text, vec![]) }
}

/// The signatures of the thinking blocks the body sends, by body message.
fn sent(body: &Value) -> Vec<String> {
    body["messages"].as_array().unwrap().iter().flat_map(|m| m["content"].as_array().unwrap().iter()).filter(|b| b["type"] == "thinking").map(|b| b["signature"].as_str().unwrap().to_string()).collect()
}

const FABLE: &str = "claude-fable-5-2";

#[test]
fn the_models_that_run_the_history_editing_check_are_the_ones_the_documentation_names() {
    // "On models with preserved thinking (Claude Fable 5.2, Claude Mythos 5.2, Claude Fable 5.1, Claude Mythos 5.1, Claude Opus 5.5,
    // Claude Sonnet 5.5, and Claude Haiku 5.5 today ...)"
    for id in ["claude-fable-5-2", "claude-fable-5-1", "claude-mythos-5-2", "claude-mythos-5-1", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-opus-5-5-20261101", "claude-sonnet-5-5[1m]"] {
        assert!(checks_history(id), "{id}");
    }
    // "From Claude Fable 5, Claude Opus 5 and earlier models, which don't run the check"; "Claude Haiku 4.5 doesn't run this check."
    for id in ["claude-fable-5", "claude-opus-5", "claude-sonnet-5", "claude-mythos-5", "claude-opus-4-8", "claude-sonnet-4-6", "claude-haiku-4-5", "claude-3-5-sonnet-20241022"] {
        assert!(!checks_history(id), "{id}");
    }
    assert!(checks_history("claude-opus-6"), "a model the pages do not name is taken as one that checks (the cautious side)");
}

#[test]
fn a_block_with_an_empty_text_goes_back_to_anthropics_api_and_nowhere_else() {
    // "When continuing on the same model, pass each thinking block back exactly as received - including blocks whose thinking text
    // is empty." DeepSeek's endpoint refused such a block ("each thinking block must contain thinking"): elsewhere, as before.
    let empty = json!({"type": "thinking", "thinking": "", "signature": "sig"});
    assert!(replayable(&empty, true) && !replayable(&empty, false));
    let unsigned = json!({"type": "thinking", "thinking": "hm", "signature": ""});
    assert!(!replayable(&unsigned, true) && !replayable(&unsigned, false), "never without a signature");
    // "Keep passing thinking blocks back unchanged on every turn, including empty ones and redacted_thinking"
    assert!(replayable(&json!({"type": "redacted_thinking", "data": "x"}), true));
    assert!(!replayable(&prefix_mark("d"), true), "the digest is never sent");
}

#[test]
fn the_reducer_keeps_every_signed_block_and_a_redacted_one_in_order_with_the_digest() {
    let mut r = Reducer::bound(Some("abc".into()));
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    for data in [
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"s1"}}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"redacted_thinking","data":"enc"}}"#,
        r#"{"type":"content_block_start","index":2,"content_block":{"type":"text"}}"#,
        r#"{"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"Hi"}}"#,
    ] {
        r.feed(&SseEvent { event: None, data: data.into() }, &tx);
    }
    let state = r.finish().provider_state.expect("kept");
    assert_eq!(state, json!([{"type": "thinking", "thinking": "", "signature": "s1"}, {"type": "redacted_thinking", "data": "enc"}, {"type": PREFIX_TYPE, "sha256": "abc"}]));
    // An answer with no reasoning stores no digest.
    assert!(Reducer::bound(Some("abc".into())).finish().provider_state.is_none());
}

#[test]
fn an_append_only_history_keeps_every_block_and_the_tools_may_be_reordered() {
    // "What keeps later blocks valid: append-only histories ... reordering tools without changing them (bound as a name-sorted set)"
    let first = vec![Message::user("hi")];
    let (_, digest) = render(FABLE, "S", &[tool("a"), tool("b")], &first, true);
    let digest = digest.expect("a model that checks gets a digest");
    let mut second = first.clone();
    second.push(answered("hello", "s1", Some(&digest)));
    second.push(Message::user("and then?"));
    let (body, _) = render(FABLE, "S", &[tool("b"), tool("a")], &second, true);
    assert_eq!(sent(&body), ["s1"]);
    assert!(!body.to_string().contains(PREFIX_TYPE), "the digest never leaves");
}

#[test]
fn a_changed_system_text_or_tool_set_drops_the_blocks_made_before_it() {
    // "Rebuilding the top-level system prompt or tools array between requests in the same conversation" invalidates every later
    // thinking block; "removing ... all of them" keeps the request valid.
    let first = vec![Message::user("hi")];
    let (_, digest) = render(FABLE, "S", &[tool("a")], &first, true);
    let mut second = first.clone();
    second.push(answered("hello", "s1", digest.as_deref()));
    second.push(Message::user("and then?"));
    assert!(sent(&render(FABLE, "S2", &[tool("a")], &second, true).0).is_empty(), "the system text changed");
    assert!(sent(&render(FABLE, "S", &[tool("a"), tool("c")], &second, true).0).is_empty(), "a tool was added");
    assert_eq!(sent(&render(FABLE, "S", &[tool("a")], &second, true).0), ["s1"], "unchanged: kept");
}

#[test]
fn only_a_leading_run_is_removed_never_a_block_in_the_middle() {
    // "Remove thinking only as a contiguous run ... a block removed from the middle, or a reorder, fails the block after the gap and
    // every one after that."
    let mut msgs = vec![Message::user("one")];
    let (_, d1) = render(FABLE, "S", &[], &msgs, true);
    msgs.push(answered("a", "s1", d1.as_deref()));
    msgs.push(Message::user("two"));
    let (_, d2) = render(FABLE, "S", &[], &msgs, true);
    msgs.push(answered("b", "s2", d2.as_deref()));
    msgs.push(Message::user("three"));
    assert_eq!(sent(&render(FABLE, "S", &[], &msgs, true).0), ["s1", "s2"]);
    // The first block has no digest (another provider, an older daemon): only it goes.
    let mut foreign = msgs.clone();
    foreign[1] = answered("a", "s1", None);
    assert_eq!(sent(&render(FABLE, "S", &[], &foreign, true).0), ["s2"], "the leading block alone");
    // The second block's prefix changed: the first goes with it, so none is left out of the middle.
    let mut late = msgs.clone();
    late[3] = answered("b", "s2", Some("not the digest of its prefix"));
    assert!(sent(&render(FABLE, "S", &[], &late, true).0).is_empty());
}

#[test]
fn a_kept_tail_after_a_summary_goes_without_its_old_thinking_and_a_new_block_stays() {
    // "Keep-tail compaction (summarize older turns, keep the most recent turns verbatim) fails on the retained turns ... strip the
    // thinking blocks from the retained turns (text and tool calls can stay)"
    let mut msgs = vec![Message::user("old"), Message::assistant("old answer", vec![]), Message::user("kept")];
    let (_, d) = render(FABLE, "S", &[], &msgs, true);
    let call = ToolCall { id: "t1".into(), name: "a".into(), input: json!({}) };
    msgs.push(Message { tool_calls: vec![call.clone()], ..answered("checking", "s-kept", d.as_deref()) });
    msgs.push(Message::tool_result(&call, "ok", false));
    // The compacted request: the summary message, then the stored messages from the cut on.
    let mut compacted = vec![Message::user("Conversation so far (summary of the first 2 messages):\n...")];
    compacted.extend(msgs[2..].iter().cloned());
    let (body, d2) = render(FABLE, "S", &[], &compacted, true);
    assert!(sent(&body).is_empty(), "the retained turn's block was made with the whole history before it");
    assert_eq!(body["messages"][2]["content"][0]["type"], "text", "its text and its call stay");
    assert_eq!(body["messages"][2]["content"][1]["type"], "tool_use");
    compacted.push(answered("done", "s-new", d2.as_deref()));
    compacted.push(Message::user("next"));
    assert_eq!(sent(&render(FABLE, "S", &[], &compacted, true).0), ["s-new"], "a block made after the summary is kept");
}

#[test]
fn a_model_without_the_check_and_another_provider_keep_todays_replay() {
    // The check runs only on the models named above; elsewhere nothing is bound and nothing is removed.
    let msgs = vec![Message::user("hi"), answered("hello", "s1", None), Message::user("and?")];
    let (body, digest) = render("claude-opus-4-8", "S", &[], &msgs, true);
    assert!(digest.is_none());
    assert_eq!(sent(&body), ["s1"], "Opus 4.8 gets its empty block back, unbound");
    // DeepSeek's endpoint (not Anthropic's API): no digest, and an empty block is not sent, as before.
    let (body, digest) = render(FABLE, "S", &[], &msgs, false);
    assert!(digest.is_none() && sent(&body).is_empty());
    let with_text = vec![Message::user("hi"), Message { provider_state: Some(json!([{"type": "thinking", "thinking": "hm", "signature": "s1"}])), ..Message::assistant("a", vec![]) }];
    let (options, config) = (ModelOptions::default(), ModelConfig::default());
    let plain = build_body(&BodyParams { model_id: "deepseek-reasoner", system: "S", messages: &with_text, tools: &[], options: &options, config: &config, caching: Caching::Auto, layout: RequestLayout::default(), anthropic_api: false });
    assert_eq!(sent(&plain), ["s1"], "a block with text still goes to every provider");
}
