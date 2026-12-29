//! The checks every part of a diagram shares: texts, ids, lists and the refusal's own quoting.

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::{MAX_ID_CHARS, MAX_QUOTE_CHARS};

#[derive(Default)]
pub(super) struct Checker {
    pub problems: Vec<String>,
}

/// The model's own text in a refusal: cut to [`MAX_QUOTE_CHARS`], control characters and overrides escaped.
pub(super) fn quoted(text: &str) -> String {
    let cut: String = text.chars().take(MAX_QUOTE_CHARS).collect();
    format!("{cut:?}")
}

/// A control character, a line separator or a bidirectional override or isolate: none may be in a text that is drawn.
fn hostile(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The value of `key`, where `null` counts as not there (a model sends it for an optional field).
pub(super) fn get<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.get(key).filter(|v| !v.is_null())
}

impl Checker {
    pub fn problem(&mut self, text: String) {
        self.problems.push(text);
    }

    /// A required text of 1 to `max` characters in one line.
    pub fn text(&mut self, obj: &Map<String, Value>, key: &str, path: &str, max: usize) -> Option<String> {
        match get(obj, key) {
            None => {
                self.problem(format!("{path}: required, 1 to {max} characters"));
                None
            }
            Some(v) => self.text_value(v, path, max),
        }
    }

    pub fn optional_text(&mut self, obj: &Map<String, Value>, key: &str, path: &str, max: usize) -> Option<String> {
        get(obj, key).and_then(|v| self.text_value(v, path, max))
    }

    fn text_value(&mut self, value: &Value, path: &str, max: usize) -> Option<String> {
        let Some(text) = value.as_str() else {
            self.problem(format!("{path}: must be a text"));
            return None;
        };
        if text.chars().any(hostile) {
            self.problem(format!("{path}: {} holds a control character or a text-direction override; write it as plain text in one line", quoted(text)));
            return None;
        }
        let n = text.chars().count();
        if text.trim().is_empty() {
            self.problem(format!("{path}: is empty, 1 to {max} characters"));
            return None;
        }
        if n > max {
            self.problem(format!("{path}: {n} characters, at most {max}"));
            return None;
        }
        Some(text.to_string())
    }

    /// A required id of 1 to 40 of `A-Za-z0-9._-`. The text is answered even when refused, so a reference to it is not refused too.
    pub fn id(&mut self, obj: &Map<String, Value>, path: &str) -> Option<String> {
        let Some(value) = get(obj, "id") else {
            self.problem(format!("{path}.id: required, 1 to {MAX_ID_CHARS} of A-Z a-z 0-9 . _ -"));
            return None;
        };
        let Some(id) = value.as_str() else {
            self.problem(format!("{path}.id: must be a text"));
            return None;
        };
        let plain = !id.is_empty() && id.chars().count() <= MAX_ID_CHARS && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !plain {
            self.problem(format!("{path}.id: {} must be 1 to {MAX_ID_CHARS} of A-Z a-z 0-9 . _ -", quoted(id)));
        }
        Some(id.to_string())
    }

    /// One of a fixed set of words. `of` names the set in the refusal.
    pub fn choice(&mut self, obj: &Map<String, Value>, key: &str, path: &str, words: &[&'static str], of: &str) -> Option<&'static str> {
        let list = words.join(", ");
        match get(obj, key) {
            None => {
                self.problem(format!("{path}: required; {of}: {list}"));
                None
            }
            Some(v) => {
                let found = v.as_str().and_then(|s| words.iter().copied().find(|w| *w == s));
                if found.is_none() {
                    let said = v.as_str().map(quoted).unwrap_or_else(|| "this value".to_string());
                    self.problem(format!("{path}: {said} is not allowed; {of}: {list}"));
                }
                found
            }
        }
    }

    /// The list under `key`: the list itself, or a JSON text holding it (parsed once), of `min` to `max` items.
    pub fn list(&mut self, obj: &Map<String, Value>, key: &str, min: usize, max: usize) -> Option<Vec<Value>> {
        let Some(value) = get(obj, key) else {
            self.problem(format!("{key}: required, a list of {min} to {max}"));
            return None;
        };
        let items = match value {
            Value::Array(items) => Some(items.clone()),
            Value::String(text) => match serde_json::from_str::<Value>(text) {
                Ok(Value::Array(items)) => Some(items),
                _ => None,
            },
            _ => None,
        };
        let Some(items) = items else {
            self.problem(format!("{key}: must be a list, or a JSON text holding one"));
            return None;
        };
        if items.len() < min || items.len() > max {
            self.problem(format!("{key}: {} items, from {min} to {max}", items.len()));
        }
        Some(items)
    }

    /// The item as an object holding only `known` fields.
    pub fn object<'a>(&mut self, item: &'a Value, path: &str, known: &[&str]) -> Option<&'a Map<String, Value>> {
        let Some(obj) = item.as_object() else {
            self.problem(format!("{path}: must be an object with {}", known.join(", ")));
            return None;
        };
        for (key, value) in obj {
            if !known.contains(&key.as_str()) && !value.is_null() {
                self.problem(format!("{path}.{}: unknown field; known: {}", quoted(key).trim_matches('"'), known.join(", ")));
            }
        }
        Some(obj)
    }

    /// Notes the id in `seen`; a second use is a problem.
    pub fn unique(&mut self, seen: &mut HashSet<String>, id: &str, path: &str) {
        if !seen.insert(id.to_string()) {
            self.problem(format!("{path}.id: {} is used twice; every id is its own", quoted(id)));
        }
    }
}
