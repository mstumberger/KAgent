//! What `kagent` prints when stdout is a terminal (without `--json`): short text. A pipe gets the envelope, exactly as the daemon sent it.

use serde_json::Value;

pub fn text(body: &Value) -> String {
    if body["ok"] == false {
        return format!("error ({}): {}", body["error"]["code"].as_str().unwrap_or("?"), body["error"]["message"].as_str().unwrap_or(""));
    }
    let data = &body["data"];
    let mut out = String::new();
    if let Some(status) = data["status"].as_str() {
        out.push_str(&format!("status: {status}\n"));
    }
    if let Some(id) = data["proposalId"].as_str() {
        out.push_str(&format!("proposal: {id}\n"));
    }
    if let Some(output) = data["output"].as_str() {
        out.push_str(output);
        out.push('\n');
    }
    for call in data["calls"].as_array().into_iter().flatten() {
        out.push_str(&format!("- {}: {}\n", call["tool"].as_str().unwrap_or("?"), call["summary"].as_str().or_else(|| call["status"].as_str()).unwrap_or("")));
        if let Some(o) = call["output"].as_str() {
            out.push_str(o);
            out.push('\n');
        }
    }
    if let Some(list) = data["tools"].as_array() {
        for t in list {
            out.push_str(&format!("{:<18} {:<9} {}\n", t["name"].as_str().unwrap_or("?"), t["access"].as_str().unwrap_or(""), t["description"].as_str().unwrap_or("").lines().next().unwrap_or("")));
        }
    }
    if out.is_empty() {
        out = serde_json::to_string_pretty(data).unwrap_or_default();
    }
    out.trim_end().to_string()
}
