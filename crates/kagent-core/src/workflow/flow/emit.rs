//! A flow as the YAML subset of `yaml.rs` (flows.md section 2.1): the file the owner's page writes. Every text is quoted, so what is read
//! back is what was written; the caller still reads it back and compares.

use serde_json::Value;

use super::definition::FlowDefinition;
use crate::workflow::emit::quote;

/// The text of a file for `def`. `Err` for a text with a control character other than a line feed or a tab.
pub fn to_yaml(def: &FlowDefinition) -> Result<String, String> {
    let json = serde_json::to_value(def).map_err(|e| e.to_string())?;
    let mut out = format!("name: {}\ndescription: {}\n", quote("name", &def.name)?, quote("description", &def.description)?);
    if let Some(budget) = json.get("budget") {
        out.push_str(&format!("budget: {}\n", inline("budget", budget)?));
    }
    out.push_str("nodes:\n");
    for (i, n) in items(&json, "nodes").iter().enumerate() {
        let at = format!("node {}", i + 1);
        // `id` and `kind` first, the other fields below them.
        let mut lines = Vec::new();
        for key in ["id", "kind"] {
            lines.push(format!("{key}: {}", inline(&at, &n[key])?));
        }
        for (key, v) in n.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "id" | "kind")) {
            lines.push(format!("{key}: {}", inline(&at, v)?));
        }
        out.push_str(&format!("  - {}\n", lines.join("\n    ")));
    }
    if def.edges.is_empty() {
        out.push_str("edges: []\n");
        return Ok(out);
    }
    out.push_str("edges:\n");
    for (i, e) in items(&json, "edges").iter().enumerate() {
        let mut parts = Vec::new();
        for key in ["from", "to", "on", "max_rounds"] {
            if let Some(v) = e.get(key) {
                parts.push(format!("{key}: {}", inline(&format!("edge {}", i + 1), v)?));
            }
        }
        out.push_str(&format!("  - {{{}}}\n", parts.join(", ")));
    }
    Ok(out)
}

fn items<'a>(json: &'a Value, key: &str) -> &'a [Value] {
    json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// A value on one line. The keys are the types' own names.
fn inline(at: &str, v: &Value) -> Result<String, String> {
    Ok(match v {
        Value::String(s) => quote(at, s)?,
        Value::Array(list) => format!("[{}]", list.iter().map(|v| inline(at, v)).collect::<Result<Vec<_>, _>>()?.join(", ")),
        Value::Object(map) => format!("{{{}}}", map.iter().map(|(k, v)| Ok(format!("{k}: {}", inline(at, v)?))).collect::<Result<Vec<_>, String>>()?.join(", ")),
        other => other.to_string(),
    })
}
