//! Diagrams in an answer (docs/specs/diagrams.md): the typed data of a `sequence` or a `waterfall`, the fixed limits of it and the
//! exact refusals. The data is model output and may carry text of a web page: it is only ever checked and drawn as text. The tool,
//! the store and the route are the daemon's (`kagentd/src/diagrams.rs`); the drawing is the page's.

use serde::Serialize;
use serde_json::{Map, Value};

mod fields;
mod sequence;
mod waterfall;

pub use sequence::{Actor, Message, MessageKind};
pub use waterfall::{Span, SpanStatus, Unit};

use fields::{Checker, quoted};

/// The whole input of a call, as JSON text, in bytes.
pub const MAX_INPUT_BYTES: usize = 64 * 1024;
/// Problems named in one refusal.
pub const MAX_PROBLEMS: usize = 12;
/// Characters of the model's own text shown in a refusal.
pub const MAX_QUOTE_CHARS: usize = 60;
pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_ID_CHARS: usize = 40;
pub const MAX_LABEL_CHARS: usize = 60;
pub const MAX_SUB_CHARS: usize = 40;
pub const MIN_ACTORS: usize = 2;
pub const MAX_ACTORS: usize = 12;
pub const MAX_MESSAGES: usize = 40;
pub const MAX_SPANS: usize = 200;
/// The largest `start` or `end`, in the diagram's unit. The page draws an axis over these: a time without a limit made it build ticks
/// without end. It also refuses a clock time in ms or smaller, which is not counted from a common zero.
pub const MAX_TIME: f64 = 1e12;
/// The types that exist. A type that is not built is not here and a call that names it is refused with these.
pub const TYPES: [&str; 2] = ["sequence", "waterfall"];
pub const EVIDENCE: [&str; 3] = ["measured", "from_source", "illustrative"];

/// Where the numbers or steps of a diagram come from: said by the model, shown as a badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    Measured,
    FromSource,
    Illustrative,
}

/// A checked diagram, with its defaults filled in: the stored form and what the route answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagram {
    pub version: u32,
    pub title: String,
    pub evidence: Evidence,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Body {
    Sequence { actors: Vec<Actor>, messages: Vec<Message> },
    Waterfall { unit: Unit, spans: Vec<Span> },
}

/// The fields every type has, then those of one type each.
const COMMON: [&str; 3] = ["title", "type", "evidence"];
const SEQUENCE: [&str; 2] = ["actors", "messages"];
const WATERFALL: [&str; 2] = ["unit", "spans"];

/// The call's input, checked. `Err` is the whole refusal: every problem at once (at most [`MAX_PROBLEMS`]), each with its place and
/// what would be right, so that one repair is enough.
pub fn check(input: &Value) -> Result<Diagram, String> {
    let Some(obj) = input.as_object() else {
        return Err(refusal(&["input: must be an object with title, type, evidence".to_string()]));
    };
    let bytes = serde_json::to_string(input).map(|s| s.len()).unwrap_or(usize::MAX);
    if bytes > MAX_INPUT_BYTES {
        return Err(refusal(&[format!("input: {bytes} bytes, at most {MAX_INPUT_BYTES}; draw less")]));
    }
    let mut c = Checker::default();
    let title = c.text(obj, "title", "title", MAX_TITLE_CHARS);
    let kind = c.choice(obj, "type", "type", &TYPES, "types");
    let evidence = match c.choice(obj, "evidence", "evidence", &EVIDENCE, "one of") {
        Some("measured") => Some(Evidence::Measured),
        Some("from_source") => Some(Evidence::FromSource),
        Some("illustrative") => Some(Evidence::Illustrative),
        _ => None,
    };
    fields_of_the_type(&mut c, obj, kind);
    let body = match kind {
        Some("sequence") => sequence::check(&mut c, obj),
        Some("waterfall") => waterfall::check(&mut c, obj),
        _ => None,
    };
    match (title, evidence, body) {
        (Some(title), Some(evidence), Some(body)) if c.problems.is_empty() => Ok(Diagram { version: 1, title, evidence, body }),
        _ => Err(refusal(&c.problems)),
    }
}

/// A field that belongs to the other type, or to none. (With no known type nothing can be said about the type's fields.)
fn fields_of_the_type(c: &mut Checker, obj: &Map<String, Value>, kind: Option<&str>) {
    for (key, value) in obj {
        let key = key.as_str();
        if COMMON.contains(&key) || value.is_null() {
            continue;
        }
        let other = if SEQUENCE.contains(&key) { Some("sequence") } else if WATERFALL.contains(&key) { Some("waterfall") } else { None };
        match (other, kind) {
            (Some(of), Some(kind)) if of != kind => {
                let own = if kind == "sequence" { "actors, messages" } else { "unit, spans" };
                c.problem(format!("{key}: belongs to a {of}; this is a {kind} ({own})"));
            }
            (Some(_), _) => {}
            (None, _) => c.problem(format!("{}: unknown field; a diagram has title, type, evidence and the fields of its type", quoted(key))),
        }
    }
}

/// `not done: ...`, the problems, and what to do next.
fn refusal(problems: &[String]) -> String {
    let total = problems.len();
    let mut out = format!("not done: the diagram has {total} problem{}.", if total == 1 { "" } else { "s" });
    for p in problems.iter().take(MAX_PROBLEMS) {
        out.push_str("\n- ");
        out.push_str(p);
    }
    if total > MAX_PROBLEMS {
        out.push_str(&format!("\n- and {} more like these", total - MAX_PROBLEMS));
    }
    out.push_str("\nNext: correct these and call diagram_show again.");
    out
}

#[cfg(test)]
mod tests;
