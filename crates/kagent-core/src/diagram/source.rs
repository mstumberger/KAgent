//! `source`: what a diagram was drawn from (diagrams.md section 13.1). It is a claim of the model: it is checked, stored and shown as
//! text, and nothing opens or reads a file because of it.

use serde::Serialize;
use serde_json::{Map, Value};

use super::fields::{get, quoted, Checker};
use super::{MAX_FILE_CHARS, MAX_NAME_CHARS, MAX_SOURCES};

/// One place a diagram was drawn from: a file of the project (with a symbol of it) or a workflow.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Source {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
}

const KNOWN: [&str; 3] = ["file", "symbol", "workflow"];

/// The list under `source`; left out is an empty one.
pub(super) fn check(c: &mut Checker, obj: &Map<String, Value>) -> Vec<Source> {
    if get(obj, "source").is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, item) in c.list(obj, "source", 0, MAX_SOURCES).iter().flatten().take(MAX_SOURCES).enumerate() {
        let path = format!("source[{i}]");
        let Some(o) = c.object(item, &path, &KNOWN) else { continue };
        let file = c.optional_text(o, "file", &format!("{path}.file"), MAX_FILE_CHARS);
        let symbol = c.optional_text(o, "symbol", &format!("{path}.symbol"), MAX_NAME_CHARS);
        let workflow = c.optional_text(o, "workflow", &format!("{path}.workflow"), MAX_NAME_CHARS);
        if get(o, "file").is_some() == get(o, "workflow").is_some() {
            c.problem(format!("{path}: takes either file (with an optional symbol) or workflow"));
        } else if get(o, "symbol").is_some() && get(o, "file").is_none() {
            c.problem(format!("{path}.symbol: belongs to a file, not to a workflow"));
        }
        if let Some(file) = &file {
            if !relative(file) {
                c.problem(format!("{path}.file: {} must be a path relative to the project, with no .. and no \\", quoted(file)));
            }
        }
        out.push(Source { file, symbol, workflow });
    }
    out
}

/// A path that stays inside the folder it is relative to, as written.
fn relative(file: &str) -> bool {
    !file.starts_with('/') && !file.starts_with('~') && !file.contains('\\') && file.split('/').all(|part| part != "..")
}
