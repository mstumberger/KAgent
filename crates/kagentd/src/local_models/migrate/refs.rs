//! The references to Ollama's models (local-models.md section 13D.2): found in the settings (every string, walked), in the `model:` line
//! of the subagent profiles and of the workflow files. Matching is exact: the provider id equal and the model equal to the store's name
//! or equal through `:latest`; a ref inside free text is not one. `memory.embeddingModel` is never rewritten.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::ollama;

/// What a place takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Chat,
    Vision,
    /// `memory.embeddingModel`: never rewritten in this stage.
    Embedding,
    /// A picture, video, music, speech or decision model: not a chat or vision place.
    Other,
}

/// Where a reference is: a settings path (keys and indexes), or a line of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Place {
    Settings { path: Vec<Value> },
    File { file: PathBuf, line: usize },
}

/// A reference found: where, the text, and the provider and model it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub at: String,
    pub place: Place,
    pub old: String,
    pub provider: String,
    pub model: String,
    pub need: Need,
}

/// `provider::model` of one of `providers`, or nothing.
pub fn split_ref<'a>(text: &'a str, providers: &[String]) -> Option<(&'a str, &'a str)> {
    let (p, m) = text.split_once("::")?;
    (!m.is_empty() && providers.iter().any(|x| x == p)).then_some((p, m))
}

/// Whether a ref's model is the store's `name` (exact, or through `:latest`, `ollama::same_id`).
pub fn names(model: &str, name: &str) -> bool {
    ollama::same_id(model, name) || ollama::same_id(name, model)
}

/// The text of a settings path: `routing.routes.main.entries[1].model`.
pub fn path_text(path: &[Value]) -> String {
    let mut out = String::new();
    for seg in path {
        match seg {
            Value::Number(n) => out.push_str(&format!("[{n}]")),
            Value::String(s) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(s);
            }
            _ => {}
        }
    }
    out
}

/// What the place at this settings path takes.
pub fn need_of(path: &[Value]) -> Need {
    let last = path.iter().rev().find_map(Value::as_str).unwrap_or("").to_ascii_lowercase();
    if last.contains("embedding") {
        Need::Embedding
    } else if last.contains("vision") {
        Need::Vision
    } else if ["imagemodel", "videomodel", "musicmodel", "decisionmodel"].contains(&last.as_str()) || ["speech", "tts", "stt", "transcri", "voice"].iter().any(|w| last.contains(w)) {
        Need::Other
    } else {
        Need::Chat
    }
}

/// The route a settings path is inside (`routing.routes.<name>...`).
fn route_name(path: &[Value]) -> Option<&str> {
    match path {
        [Value::String(a), Value::String(b), Value::String(name), ..] if a == "routing" && b == "routes" => Some(name),
        _ => None,
    }
}

fn rank(n: Need) -> u8 {
    match n {
        Need::Chat => 0,
        Need::Vision => 1,
        Need::Other => 2,
        Need::Embedding => 3,
    }
}

/// What the entries of a route must be: the strongest of the places that name `route::<name>` (a `visionModel` makes them vision
/// places) and of the route's own `job`. A route nothing names is a chat place.
fn route_need(settings: &Value, name: &str) -> Need {
    let want = format!("route::{name}");
    let mut need = if settings["routing"]["routes"][name]["job"] == "vision" { Need::Vision } else { Need::Chat };
    super::apply_refs::strings(settings, &mut Vec::new(), &mut |path, text| {
        if text == want && route_name(path).is_none() && rank(need_of(path)) > rank(need) {
            need = need_of(path);
        }
    });
    need
}

/// Every reference of the settings to one of `providers` (the `projectRules` section holds provider ids, not refs, and is not walked).
pub fn in_settings(settings: &Value, providers: &[String]) -> Vec<Found> {
    fn walk(v: &Value, path: &mut Vec<Value>, providers: &[String], out: &mut Vec<Found>) {
        match v {
            Value::String(s) => {
                if let Some((p, m)) = split_ref(s, providers) {
                    out.push(Found { at: path_text(path), place: Place::Settings { path: path.clone() }, old: s.clone(), provider: p.into(), model: m.into(), need: need_of(path) });
                }
            }
            Value::Array(items) => {
                for (i, x) in items.iter().enumerate() {
                    path.push(Value::from(i));
                    walk(x, path, providers, out);
                    path.pop();
                }
            }
            Value::Object(map) => {
                for (k, x) in map {
                    if path.is_empty() && k == crate::project_rules::KEY {
                        continue;
                    }
                    path.push(Value::from(k.clone()));
                    walk(x, path, providers, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(settings, &mut Vec::new(), providers, &mut out);
    for f in &mut out {
        if let Place::Settings { path } = &f.place {
            if let Some(name) = route_name(path) {
                f.need = route_need(settings, name);
            }
        }
    }
    out
}

/// The value of a `model:` line that is exactly `<indent>model: <ref>` (the ref may be quoted): `(indent, ref, quote)`.
pub fn model_line(line: &str) -> Option<(&str, &str, &str)> {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    let value = body.strip_prefix("model: ")?;
    for q in ["\"", "'"] {
        if let Some(inner) = value.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return (!inner.is_empty() && !inner.contains(['"', '\'', ' ', '#'])).then_some((indent, inner, q));
        }
    }
    (!value.is_empty() && !value.contains([' ', '\t', '#', '"', '\''])).then_some((indent, value, ""))
}

/// The files of `dir` with one of `exts` (regular files by their own entry type, sorted).
pub fn files_of(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e)))
        .collect();
    out.sort();
    out
}

/// Every reference in the `model:` lines of these files; `label` names the folder in `at` (`agents`, `workflows`).
pub fn in_files(files: &[PathBuf], label: &str, providers: &[String]) -> Vec<Found> {
    let mut out = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        for (i, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Some((_, value, _)) = model_line(line) else { continue };
            if let Some((p, m)) = split_ref(value, providers) {
                out.push(Found { at: format!("{label}/{name}:{}", i + 1), place: Place::File { file: f.clone(), line: i + 1 }, old: value.into(), provider: p.into(), model: m.into(), need: Need::Chat });
            }
        }
    }
    out
}
