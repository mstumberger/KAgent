//! The secrets of a kubeconfig, and of what kubectl's sign-in helpers cache beside it (token-guard.md section 3; security work). Such a file
//! is mostly ordinary words (`cluster`, `default`, `name`), so only the values of the keys that hold a secret are taken, from its YAML and
//! its JSON form. No YAML parser: a form this does not read (an alias, an escape inside a quoted value) leaves the value unknown.

use std::sync::LazyLock;

use base64::Engine;
use regex::Regex;
use serde_json::Value;

/// The keys whose value is a secret; `_` counts as `-`.
const KEYS: &[&str] = &["token", "password", "client-key-data", "id-token", "refresh-token", "access-token", "client-secret", "secret"];
/// A shorter value would hide ordinary words everywhere.
const SHORTEST: usize = 6;
/// What kubectl itself puts in the place of a secret.
const HIDDEN: &[&str] = &["REDACTED", "DATA+OMITTED"];

pub(super) fn secrets(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    match serde_json::from_str::<Value>(text) {
        Ok(v) => json(&v, &mut found),
        Err(_) => yaml(text, &mut found),
    }
    found.retain(|v| v.len() >= SHORTEST && !HIDDEN.contains(&v.as_str()));
    // A key shown decoded is the key too.
    let keys: Vec<String> = found.iter().filter_map(|v| base64::engine::general_purpose::STANDARD.decode(v).ok()).filter_map(|b| String::from_utf8(b).ok()).flat_map(|pem| super::private_keys(&pem)).collect();
    found.extend(keys);
    found
}

fn json(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                match v {
                    Value::String(s) if KEYS.contains(&k.replace('_', "-").as_str()) => out.push(s.trim().to_string()),
                    v => json(v, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| json(v, out)),
        _ => {}
    }
}

/// A key of the list as a YAML key, quoted or not, in a block or in `{...}`.
static KEY: LazyLock<Regex> = LazyLock::new(|| {
    let keys = KEYS.join("|").replace('-', "[-_]");
    Regex::new(&format!(r#"(?:^|[\s{{,])["']?(?:{keys})["']?\s*:(?:\s+|$)"#)).expect("static")
});

fn yaml(text: &str, out: &mut Vec<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    for (i, line) in lines.iter().enumerate() {
        for m in KEY.find_iter(line) {
            let mut rest = line[m.end()..].trim();
            // A tag (`!!str`) or an anchor (`&t`) before the value.
            while rest.starts_with(['!', '&']) {
                rest = rest.split_once(char::is_whitespace).map_or("", |(_, r)| r.trim_start());
            }
            let below = rest.is_empty() || rest.starts_with(['|', '>', '#']);
            if below {
                // The value stands on the deeper lines that follow; a deeper `key: value` is no part of it.
                let of_key = indent(line);
                let parts: Vec<&str> = lines[i + 1..].iter().take_while(|l| l.trim().is_empty() || indent(l) > of_key).map(|l| l.trim()).filter(|l| !l.is_empty() && !l.contains(": ")).collect();
                out.extend(parts.iter().map(|p| p.to_string()));
                out.push(parts.concat());
            } else {
                out.push(scalar(rest, line[..m.end()].contains('{')));
            }
        }
    }
}

/// The value at the start of `rest`; `flow`: inside `{...}`, where `,` and `}` end it.
fn scalar(rest: &str, flow: bool) -> String {
    for quote in ['"', '\''] {
        if let Some(inner) = rest.strip_prefix(quote) {
            return inner.split(quote).next().unwrap_or("").to_string();
        }
    }
    let end = if flow { rest.find([',', '}']) } else { None }.or_else(|| rest.find(" #")).unwrap_or(rest.len());
    rest[..end].trim().to_string()
}
