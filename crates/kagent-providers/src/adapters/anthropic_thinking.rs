//! Replayed reasoning on Anthropic's own API (context.md section 6.6). Facts: the API reference bundled with Claude Code 2.1.345,
//! `shared/model-migration.md` ("Breaking change 3: thinking blocks are preserved only in the conversation that produced them") and
//! `shared/prompt-caching.md`; from documentation, not recorded.
//!
//! - Every thinking block is passed back as it came, also one whose text is empty (the default `display: "omitted"` returns only a
//!   signature): "pass each thinking block back exactly as received - including blocks whose `thinking` text is empty".
//! - On the models that run the history-editing check (`checks_history`) a block is bound to the `system` text, the set of tools
//!   and every message before it. KAgent stores, with the blocks of an answer, the digest of that prefix as it sent it. Before a
//!   request, a block whose prefix is no longer the same (a compaction kept it, the system text or the tool set changed, it came from
//!   another provider) is not sent, and neither is any block before it: "removing a leading run of thinking blocks, oldest first ...
//!   keeps later blocks valid"; removing one from the middle would invalidate every block after it.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// The element of `provider_state` that holds the digest of the prefix the blocks of an answer were made with. Never sent.
pub const PREFIX_TYPE: &str = "kagent.prefix";

/// The models the documentation names as running the history-editing check ("Claude Fable 5.2, Claude Mythos 5.2, Claude Fable
/// 5.1, Claude Mythos 5.1, Claude Opus 5.5, Claude Sonnet 5.5, and Claude Haiku 5.5 today").
const CHECKED: [&str; 7] = ["claude-fable-5-1", "claude-fable-5-2", "claude-mythos-5-1", "claude-mythos-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];
/// Models the documentation says do not run it ("From Claude Fable 5, Claude Opus 5 and earlier models, which don't run the
/// check"; "Claude Haiku 4.5 doesn't run this check"), by their whole id.
const UNCHECKED: [&str; 5] = ["claude-fable-5", "claude-mythos-5", "claude-opus-5", "claude-sonnet-5", "claude-mythos-preview"];
/// ... and by the start of their id: the 4.x and older families.
const UNCHECKED_FAMILIES: [&str; 6] = ["claude-opus-4", "claude-sonnet-4", "claude-haiku-4", "claude-3", "claude-2", "claude-instant"];

/// The model id without a dated suffix (`-20260101`) or a window suffix (`[1m]`), lower case.
fn base_id(model_id: &str) -> String {
    let id = model_id.trim().to_lowercase();
    let id = id.split('[').next().unwrap_or_default().to_string();
    match id.rsplit_once('-') {
        Some((head, tail)) if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) => head.to_string(),
        _ => id,
    }
}

/// Whether `model_id` runs the history-editing check. A model the documentation does not name either way counts as one that does:
/// the cautious side costs only the shortening of old payloads (context.md section 6.6), the other side a refused request.
pub fn checks_history(model_id: &str) -> bool {
    let id = base_id(model_id);
    if CHECKED.contains(&id.as_str()) {
        return true;
    }
    !(UNCHECKED.contains(&id.as_str()) || UNCHECKED_FAMILIES.iter().any(|f| id.starts_with(f)))
}

/// Whether a stored block is sent: a thinking block with its signature (on Anthropic's own API also with an empty text; elsewhere,
/// as before, only with text: DeepSeek's endpoint refused "each thinking block must contain thinking"), a redacted block as it is.
pub fn replayable(block: &Value, anthropic_api: bool) -> bool {
    let text = |k: &str| block.get(k).and_then(Value::as_str).unwrap_or_default();
    match block.get("type").and_then(Value::as_str) {
        Some("redacted_thinking") => !text("data").is_empty(),
        Some("thinking") => !text("signature").trim().is_empty() && (anthropic_api || !text("thinking").trim().is_empty()),
        _ => false,
    }
}

/// The digest stored with the blocks of an answer, when there is one.
pub fn stored_digest(state: Option<&Value>) -> Option<&str> {
    state?.as_array()?.iter().find(|b| b.get("type").and_then(Value::as_str) == Some(PREFIX_TYPE)).and_then(|b| b.get("sha256")).and_then(Value::as_str)
}

/// The element that carries `digest` in `provider_state`.
pub fn prefix_mark(digest: &str) -> Value {
    json!({"type": PREFIX_TYPE, "sha256": digest})
}

fn is_thinking(block: &Value) -> bool {
    matches!(block.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking"))
}

fn feed(h: &mut Sha256, part: &[u8]) {
    h.update((part.len() as u64).to_le_bytes());
    h.update(part);
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A message as the check sees it: its blocks without thinking (earlier blocks are not part of a block's prefix; each records the one
/// before it instead).
fn feed_message(h: &mut Sha256, msg: &Value) {
    let blocks: Vec<&Value> = msg["content"].as_array().map(|b| b.iter().filter(|b| !is_thinking(b)).collect()).unwrap_or_default();
    feed(h, msg["role"].as_str().unwrap_or_default().as_bytes());
    feed(h, serde_json::to_string(&blocks).unwrap_or_default().as_bytes());
}

/// Bind the thinking of a request (`msgs`: the body's messages, before any cache marker) to its prefix. `stored` names, for each
/// body message that carries thinking blocks, the digest stored with them (`None`: none, an older daemon or another provider).
/// Every thinking block up to the last one whose stored digest is not the digest of its prefix now is removed (a leading run).
/// Returns the digest of the whole request: the prefix of the answer it gets.
pub fn bind(system: &str, tools: &[Value], msgs: &mut [Value], stored: &[(usize, Option<String>)]) -> String {
    let mut h = Sha256::new();
    feed(&mut h, system.as_bytes());
    // The tools are bound as a set sorted by name: reordering them is not an edit.
    let mut sorted: Vec<&Value> = tools.iter().collect();
    sorted.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    feed(&mut h, serde_json::to_string(&sorted).unwrap_or_default().as_bytes());
    let mut last_bad: Option<usize> = None;
    for (i, msg) in msgs.iter().enumerate() {
        if let Some((_, digest)) = stored.iter().find(|(at, _)| *at == i) {
            if digest.as_deref() != Some(hex(h.clone()).as_str()) {
                last_bad = Some(i);
            }
        }
        feed_message(&mut h, msg);
    }
    if let Some(last) = last_bad {
        for msg in msgs.iter_mut().take(last + 1).filter(|m| m["role"] == "assistant") {
            if let Some(blocks) = msg["content"].as_array_mut() {
                blocks.retain(|b| !is_thinking(b));
            }
        }
    }
    hex(h)
}

#[cfg(test)]
#[path = "anthropic_thinking_tests.rs"]
mod tests;
