//! The tags of a model (models.md section 14.0): what its server lists, what KAgent reads from the model itself (local providers only), and
//! what the owner added or hid. Shown and searched only: nothing may depend on a tag.

use serde::{Deserialize, Serialize};

use crate::config::{ModelEntry, ProviderEntry};
use crate::ModelConfig;

/// At most this many tags of one kind on a model, each at most this long.
pub const MAX_TAGS: usize = 8;
pub const MAX_TAG_CHARS: usize = 24;

/// The tags a row stores. Its fields sit on the row itself (`tags`, `ownTags`, `hiddenTags`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTags {
    /// What the server's list gives, written by a fetch.
    #[serde(default, rename = "tags", skip_serializing_if = "Vec::is_empty")]
    pub listed: Vec<String>,
    /// The owner's own; a fetch never touches them.
    #[serde(default, rename = "ownTags", skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<String>,
    /// Listed or automatic tags the owner does not want to see.
    #[serde(default, rename = "hiddenTags", skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

impl From<Vec<String>> for ModelTags {
    fn from(listed: Vec<String>) -> Self {
        Self { listed, ..Default::default() }
    }
}

/// Whether `tag` is a tag as it is kept: 1 to 24 characters of `a-z`, `0-9`, `-`, `_` and `.`.
pub fn is_plain(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= MAX_TAG_CHARS && tag.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
}

/// The tags a list of the owner's becomes: trimmed, lower-cased, a space made a hyphen; or why it is refused.
pub fn checked(tags: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let tag = t.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("-");
        if !is_plain(&tag) {
            return Err(format!("'{}' is not a tag: 1 to {MAX_TAG_CHARS} characters of a-z, 0-9, hyphen, underscore and dot", t.chars().take(40).collect::<String>()));
        }
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    if out.len() > MAX_TAGS {
        return Err(format!("at most {MAX_TAGS} tags"));
    }
    Ok(out)
}

/// `35b`, `1.5b`, `270m`: a number with a unit of parameters.
fn is_size(word: &str) -> bool {
    word.strip_suffix(['b', 'm']).is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()) && n.ends_with(|c: char| c.is_ascii_digit()) && n.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

/// `a3b`: the active parameters of a mixture of experts.
fn is_active(word: &str) -> bool {
    word.strip_prefix('a').is_some_and(is_size)
}

/// `q4_k_m`, `iq3_xxs`, `q8_0`: the name of a GGUF quantisation.
fn is_quant(word: &str) -> bool {
    let rest = word.strip_prefix("iq").or_else(|| word.strip_prefix('q'));
    rest.is_some_and(|r| r.as_bytes().first().is_some_and(u8::is_ascii_digit) && r.as_bytes().get(1) == Some(&b'_')) || matches!(word, "bf16" | "fp16" | "f16" | "f32")
}

/// What the model's id and its settings say, for a model of a local provider (as Ollama's library marks its models); none for any other.
pub fn automatic(provider: &ProviderEntry, model: &ModelEntry, effective: &ModelConfig) -> Vec<String> {
    if !crate::local::is_local(provider) {
        return Vec::new();
    }
    let id = model.id.to_ascii_lowercase();
    let words: Vec<&str> = id.split(['/', ':', '-', ' ', '@']).filter(|w| !w.is_empty()).collect();
    let mut out: Vec<String> = Vec::new();
    let mut add = |tag: &str| {
        if is_plain(tag) && !out.iter().any(|t| t == tag) {
            out.push(tag.to_string());
        }
    };
    if model.details.as_ref().is_some_and(|d| d.kind == "embedding") || words.iter().any(|w| w.starts_with("embed")) {
        add("embedding");
    }
    if effective.supports_image {
        add("vision");
    }
    // The catch-all rule offers `disabled` and `enabled` to every model: only levels a server or a rule named say that this one thinks.
    if effective.reasoning_levels.iter().any(|l| !matches!(l.as_str(), "off" | "disabled" | "enabled")) {
        add("thinking");
    }
    for (word, tag) in [("coder", "code"), ("code", "code"), ("uncensored", "uncensored"), ("abliterated", "uncensored")] {
        if words.contains(&word) {
            add(tag);
        }
    }
    if words.iter().any(|w| is_active(w)) {
        add("moe");
    }
    for w in words.iter().filter(|w| is_size(w) || is_quant(w)) {
        add(w);
    }
    out
}

/// The tags that are shown: listed, automatic, then the owner's, each once, without the hidden ones.
pub fn shown(provider: &ProviderEntry, model: &ModelEntry, effective: &ModelConfig) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in model.tags.listed.iter().cloned().chain(automatic(provider, model, effective)).filter(|t| !model.tags.hidden.contains(t)).chain(model.tags.own.iter().cloned()) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(v: serde_json::Value) -> ModelEntry {
        serde_json::from_value(v).unwrap()
    }

    fn at(base: &str) -> ProviderEntry {
        serde_json::from_value(json!({"id": "p", "name": "P", "templateId": "strata", "api": {"baseUrl": base}})).unwrap()
    }

    const HERE: &str = "http://127.0.0.1:8090/v1";

    #[test]
    fn automatic_tags_come_from_the_id_and_the_settings() {
        let config = ModelConfig { supports_image: true, reasoning_levels: vec!["off".into(), "high".into()], ..Default::default() };
        let m = row(json!({"id": "unsloth/Qwen4-35B-A3B-Coder-UD-IQ4_XS"}));
        assert_eq!(automatic(&at(HERE), &m, &config), ["vision", "thinking", "code", "moe", "35b", "iq4_xs"]);
        assert!(automatic(&at("https://api.example.com/v1"), &m, &config).is_empty(), "a cloud model gets none");
        // The levels the catch-all gives every model say nothing.
        let plain = ModelConfig { reasoning_levels: vec!["disabled".into(), "enabled".into()], ..Default::default() };
        assert_eq!(automatic(&at(HERE), &row(json!({"id": "nomic-embed-text:v1.5"})), &plain), ["embedding"]);
        assert!(automatic(&at(HERE), &row(json!({"id": "phi-4-mini"})), &plain).is_empty());
    }

    #[test]
    fn the_owners_tags_stay_and_hidden_ones_are_gone() {
        let m = row(json!({"id": "qwen4-35b", "tags": ["security", "35b"], "ownTags": ["daily", "vision"], "hiddenTags": ["35b", "vision"]}));
        let config = ModelConfig { supports_image: true, ..Default::default() };
        assert_eq!(shown(&at(HERE), &m, &config), ["security", "daily", "vision"], "a tag of the owner's own is shown also when the automatic one is hidden");
        // The row's file form keeps the three lists on the row itself.
        let back = serde_json::to_value(&m).unwrap();
        assert_eq!((back["tags"].clone(), back["ownTags"].clone()), (json!(["security", "35b"]), json!(["daily", "vision"])));
        assert!(serde_json::to_value(row(json!({"id": "m"}))).unwrap().get("ownTags").is_none());
    }

    #[test]
    fn a_typed_tag_is_cleaned_or_refused() {
        let own = |t: &[&str]| checked(&t.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(own(&[" Daily  use ", "daily-use", "v1.5"]).unwrap(), ["daily-use", "v1.5"]);
        for bad in ["", "<b>", "a\u{202e}b", "abcdefghijklmnopqrstuvwxyz"] {
            assert!(own(&[bad]).is_err(), "{bad}");
        }
        assert!(own(&["1", "2", "3", "4", "5", "6", "7", "8", "9"]).is_err());
    }
}
