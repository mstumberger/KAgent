//! The output contract of a profile (agents.md section 12): the shape a subagent's answer must have, checked by code. The
//! answer is a model's text and so untrusted: it is only parsed, looked up by pointer and type-checked. Problems hold field
//! names and types, never a value. Everything here is pure: no file, no model.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub const MAX_FIELDS: usize = 20;
pub const MAX_POINTER_CHARS: usize = 200;
const MAX_NAME_CHARS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Format {
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldType {
    String,
    Number,
    Integer,
    Boolean,
    Array,
    Object,
}

impl FieldType {
    pub fn name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Number => "number",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Array => "array",
            Self::Object => "object",
        }
    }

    fn fits(self, value: &Value) -> bool {
        match self {
            Self::String => value.is_string(),
            Self::Number => value.is_number(),
            Self::Integer => value.is_i64() || value.is_u64(),
            Self::Boolean => value.is_boolean(),
            Self::Array => value.is_array(),
            Self::Object => value.is_object(),
        }
    }
}

/// What a JSON value is, in the words of a problem.
fn found(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Field {
    pub name: String,
    /// RFC 6901.
    pub pointer: String,
    pub r#type: FieldType,
    #[serde(default = "yes")]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutputContract {
    pub format: Format,
    pub fields: Vec<Field>,
}

fn valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME_CHARS && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// RFC 6901: empty, or `/`-separated tokens in which `~` is only followed by `0` or `1`.
fn valid_pointer(pointer: &str) -> bool {
    let escapes = pointer.split('~').skip(1).all(|rest| rest.starts_with(['0', '1']));
    (pointer.is_empty() || pointer.starts_with('/')) && escapes && !pointer.chars().any(char::is_control)
}

/// Why `c` is not a valid contract (agents.md 12.1).
pub fn check(c: &OutputContract) -> Result<(), String> {
    if c.fields.is_empty() || c.fields.len() > MAX_FIELDS {
        return Err(format!("output: 1 to {MAX_FIELDS} fields, not {}", c.fields.len()));
    }
    let mut seen = BTreeSet::new();
    for field in &c.fields {
        if !valid_name(&field.name) {
            return Err(format!("output: the field name '{}' is not valid: a lowercase letter, then lowercase letters, digits or _, at most {MAX_NAME_CHARS}", field.name.escape_debug()));
        }
        if !seen.insert(field.name.as_str()) {
            return Err(format!("output: the field '{}' is there twice", field.name));
        }
        if field.pointer.chars().count() > MAX_POINTER_CHARS || !valid_pointer(&field.pointer) {
            return Err(format!("output: the pointer of '{}' is not a JSON pointer of at most {MAX_POINTER_CHARS} characters (it starts with /)", field.name));
        }
    }
    Ok(())
}

/// A hash of the contract, so a stored answer fact says which shape it was checked against.
pub fn hash(c: &OutputContract) -> String {
    let bytes = serde_json::to_vec(c).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// One level of the schema built from the pointers.
#[derive(Default)]
struct Node {
    typed: Option<FieldType>,
    children: BTreeMap<String, Node>,
    required: bool,
}

impl Node {
    fn schema(&self) -> Value {
        if self.children.is_empty() {
            return json!({ "type": self.typed.map_or("object", FieldType::name) });
        }
        // Only array indices below: an array whose items hold them all.
        if self.typed != Some(FieldType::Object) && self.children.keys().all(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())) {
            let first = self.children.values().next().map(Node::schema).unwrap_or_default();
            return json!({ "type": "array", "items": first });
        }
        let properties: Map<String, Value> = self.children.iter().map(|(k, n)| (k.clone(), n.schema())).collect();
        let required: Vec<&String> = self.children.iter().filter(|(_, n)| n.required).map(|(k, _)| k).collect();
        json!({ "type": "object", "properties": properties, "required": required })
    }
}

/// The JSON schema of the answer, for the one retry (agents.md 12.4).
pub fn schema(c: &OutputContract) -> Value {
    let mut root = Node::default();
    for field in &c.fields {
        let mut node = &mut root;
        for token in field.pointer.split('/').skip(1) {
            node = node.children.entry(token.replace("~1", "/").replace("~0", "~")).or_default();
            node.required |= field.required;
        }
        node.typed = Some(field.r#type);
    }
    root.schema()
}

/// What the child is told (agents.md 12.2).
pub fn shape_lines(c: &OutputContract) -> String {
    let mut out = String::from("Your answer must hold these fields (JSON pointer: type):\n");
    for f in &c.fields {
        let optional = if f.required { "" } else { ", optional" };
        out.push_str(&format!("- {}: {}{optional} ({})\n", f.pointer, f.r#type.name(), f.name));
    }
    out.push_str("End with one JSON value in a ```json block; nothing after it.\n");
    out
}

/// The message of the one retry.
pub fn retry_text(problems: &[String]) -> String {
    format!("Your answer did not follow the output shape of this job: {}. Answer again with only the JSON value, in that shape.", problems.join("; "))
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// Every field of the contract; `null` for one that is missing or of the wrong type.
    pub fields: BTreeMap<String, Value>,
    pub missing: Vec<String>,
    pub problems: Vec<String>,
}

impl Extracted {
    pub fn valid(&self) -> bool {
        self.problems.is_empty()
    }
}

/// The body of the first ```` ```json ```` block that is closed.
fn fenced(answer: &str) -> Option<String> {
    let mut lines = answer.lines();
    lines.by_ref().find(|l| l.trim().strip_prefix("```").is_some_and(|lang| lang.trim().eq_ignore_ascii_case("json")))?;
    let mut body = Vec::new();
    for line in lines {
        if line.trim().starts_with("```") {
            return Some(body.join("\n"));
        }
        body.push(line);
    }
    None
}

/// Read `answer` against `c` (agents.md 12.3). A value that is not there is never guessed.
pub fn extract(answer: &str, c: &OutputContract) -> Extracted {
    let text = fenced(answer).unwrap_or_else(|| answer.trim().to_string());
    let parsed: Option<Value> = serde_json::from_str(&text).ok();
    let mut out = Extracted { fields: BTreeMap::new(), missing: Vec::new(), problems: Vec::new() };
    if parsed.is_none() {
        out.problems.push("the answer is not one JSON value".into());
    }
    for field in &c.fields {
        let value = parsed.as_ref().and_then(|v| v.pointer(&field.pointer)).filter(|v| !v.is_null());
        let kept = match value {
            Some(v) if field.r#type.fits(v) => v.clone(),
            other => {
                out.missing.push(field.name.clone());
                match other {
                    Some(v) => out.problems.push(format!("{}: expected {}, found {}", field.name, field.r#type.name(), found(v))),
                    None if field.required && parsed.is_some() => out.problems.push(format!("{}: missing", field.name)),
                    None => {}
                }
                Value::Null
            }
        };
        out.fields.insert(field.name.clone(), kept);
    }
    out
}

#[cfg(test)]
mod tests;
