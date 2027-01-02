//! What a node gives to the nodes after it (flows.md section 2.4): a text and named values, both capped. It is data, never instructions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

pub const MAX_OUTPUT_BYTES: usize = 16 * 1024;
pub const MAX_FIELDS: usize = 32;
pub const MAX_FIELD_CHARS: usize = 500;
/// The items of a list a `for_each` runs over (flows.md section 3.7): more is a failed node, never a cut list.
pub const MAX_ITEMS: usize = 20;
pub const MAX_ITEM_CHARS: usize = 500;

/// An item as it was given; `None`: it was no text.
pub type Item = Option<String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Bool(bool),
    Number(Number),
    Text(String),
}

impl Scalar {
    pub fn text(&self) -> String {
        match self {
            Self::Bool(b) => b.to_string(),
            Self::Number(n) => n.to_string(),
            Self::Text(t) => t.clone(),
        }
    }

    /// The number it is, also when a text holds nothing but one.
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Bool(_) => None,
            Self::Number(n) => n.as_f64(),
            Self::Text(t) => t.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
        }
    }
}

impl From<&str> for Scalar {
    fn from(t: &str) -> Self {
        Self::Text(t.chars().take(MAX_FIELD_CHARS).collect())
    }
}

impl From<bool> for Scalar {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}

impl From<u64> for Scalar {
    fn from(n: u64) -> Self {
        Self::Number(n.into())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub ok: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Scalar>,
    /// The lists a `for_each` reads, each with one item and one character over the limit at most, so that too many are seen.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lists: BTreeMap<String, Vec<Item>>,
}

impl Output {
    /// The beginning of `text`.
    pub fn new(ok: bool, text: &str) -> Self {
        let mut end = text.len().min(MAX_OUTPUT_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Self { ok, text: text[..end].to_string(), fields: BTreeMap::new(), lists: BTreeMap::new() }
    }

    /// The end of `text`: a command says what went wrong last.
    pub fn of_end(ok: bool, text: &str) -> Self {
        let mut from = text.len().saturating_sub(MAX_OUTPUT_BYTES);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        Self { ok, text: text[from..].to_string(), fields: BTreeMap::new(), lists: BTreeMap::new() }
    }

    /// A value of the engine's own: it wins over one of the same name.
    pub fn with(mut self, name: &str, value: impl Into<Scalar>) -> Self {
        self.fields.insert(name.to_string(), value.into());
        self
    }
}

/// `^[a-z][a-z0-9_]{0,39}$`
pub fn valid_field(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 40 && chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The values of a worker's answer: the last fenced `json` block that is an object, of it the texts, numbers and true/false with a good name.
pub fn fields_of(answer: &str) -> BTreeMap<String, Scalar> {
    last_object(answer)
        .into_iter()
        .filter(|(name, _)| valid_field(name))
        .filter_map(|(name, v)| {
            let v = match v {
                Value::Bool(b) => Scalar::Bool(b),
                Value::Number(n) => Scalar::Number(n),
                Value::String(s) => Scalar::from(s.as_str()),
                _ => return None,
            };
            Some((name, v))
        })
        // One place is the engine's own `changed_files`.
        .take(MAX_FIELDS - 1)
        .collect()
}

/// The lists `names` of the same block. What is no list is not there.
pub fn lists_of(answer: &str, names: &[String]) -> BTreeMap<String, Vec<Item>> {
    let object = if names.is_empty() { Default::default() } else { last_object(answer) };
    let items = |v: &Value| v.as_array().map(|a| a.iter().take(MAX_ITEMS + 1).map(|v| v.as_str().map(|s| s.chars().take(MAX_ITEM_CHARS + 1).collect())).collect());
    names.iter().filter_map(|n| Some((n.clone(), items(object.get(n)?)?))).collect()
}

fn last_object(answer: &str) -> serde_json::Map<String, Value> {
    blocks(answer).into_iter().rev().find_map(|b| serde_json::from_str::<Value>(&b).ok().and_then(|v| v.as_object().cloned())).unwrap_or_default()
}

fn blocks(text: &str) -> Vec<String> {
    let (mut out, mut open): (Vec<String>, Option<String>) = (Vec::new(), None);
    for line in text.lines() {
        let fence = line.trim();
        match open.as_mut() {
            None if fence.eq_ignore_ascii_case("```json") => open = Some(String::new()),
            None => {}
            Some(_) if fence == "```" => out.extend(open.take()),
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_json_block_gives_the_plain_values_with_good_names() {
        let answer = "```json\n{\"risk\": 1}\n```\nmore\n```json\n{\"risk\": 7, \"verdict\": \"pass\", \"sure\": true, \"Bad\": 1, \"list\": [1], \"none\": null}\n```\nend";
        let f = fields_of(answer);
        assert_eq!(f.keys().map(String::as_str).collect::<Vec<_>>(), ["risk", "sure", "verdict"]);
        assert_eq!((f["risk"].number(), f["verdict"].text(), f["sure"].text()), (Some(7.0), "pass".to_string(), "true".to_string()));
        for none in ["", "risk: 7", "```json\nnot json\n```", "```json\n[1, 2]\n```", "```json\n{\"risk\": 7}"] {
            assert!(fields_of(none).is_empty(), "{none}");
        }
        let many: serde_json::Map<String, Value> = (0..50).map(|n| (format!("f{n}"), n.into())).collect();
        assert_eq!(fields_of(&format!("```json\n{}\n```", Value::Object(many))).len(), MAX_FIELDS - 1);
        assert_eq!(fields_of(&format!("```json\n{{\"t\": \"{}\"}}\n```", "x".repeat(900)))["t"].text().len(), MAX_FIELD_CHARS);
    }

    #[test]
    fn a_text_is_cut_at_a_character_from_either_side() {
        let long = format!("A{}Z", "ž".repeat(MAX_OUTPUT_BYTES));
        let (head, tail) = (Output::new(true, &long), Output::of_end(false, &long));
        assert!(head.text.len() <= MAX_OUTPUT_BYTES && head.text.starts_with('A') && !head.text.ends_with('Z'));
        assert!(tail.text.len() <= MAX_OUTPUT_BYTES && tail.text.ends_with('Z') && !tail.text.starts_with('A'));
        assert_eq!(Output::new(true, "short").text, "short");
    }

    #[test]
    fn a_text_that_is_a_number_counts_as_one() {
        assert_eq!(Scalar::from(" 4.5 ").number(), Some(4.5));
        assert!(Scalar::from("four").number().is_none() && Scalar::from("NaN").number().is_none() && Scalar::Bool(true).number().is_none());
    }
}
