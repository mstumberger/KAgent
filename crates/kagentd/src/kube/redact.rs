//! What of a cluster may be shown (kubernetes.md section 7; security work). `object` makes the only type the views take, with every place a
//! secret stands emptied; `text` cleans a free text. Best effort for free text: a secret in a form nobody knows stays.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use super::table::{Kind, SECRET};

/// An object of a cluster without its secrets. Only `object` and `list` make one.
#[derive(Debug, Clone)]
pub struct Redacted(Value);

impl Redacted {
    pub fn value(&self) -> &Value {
        &self.0
    }
}

const KEPT_ANNOTATIONS: [&str; 2] = ["kubernetes.io/change-cause", "deployment.kubernetes.io/revision"];
/// Fields that hold commands, headers or copies of the object: no view shows them.
const DROPPED: [&str; 9] = ["managedFields", "command", "args", "lifecycle", "livenessProbe", "readinessProbe", "startupProbe", "httpHeaders", "stringData"];

/// One object of `kind` as kubectl printed it.
pub fn object(v: Value, kind: &Kind) -> Result<Redacted, String> {
    if kind.word == SECRET || v["kind"].as_str() != Some(kind.json) {
        return Err(format!("the answer is not a {}: nothing of it is shown", kind.word));
    }
    Ok(Redacted(emptied(v)))
}

/// The items of a list of `kind`.
pub fn list(mut v: Value, kind: &Kind) -> Result<Vec<Redacted>, String> {
    items(&mut v)?.into_iter().map(|i| object(i, kind)).collect()
}

/// The items of a list of events. kubectl's typed lists may leave `kind` out of each item (not known: section 2, M5); another kind is refused.
pub fn events(mut v: Value) -> Result<Vec<Redacted>, String> {
    items(&mut v)?.into_iter().map(|i| if matches!(i["kind"].as_str(), None | Some("" | "Event")) { Ok(Redacted(emptied(i))) } else { Err("the answer is not a list of events: nothing of it is shown".into()) }).collect()
}

fn items(v: &mut Value) -> Result<Vec<Value>, String> {
    match v.get_mut("items").map(Value::take) {
        Some(Value::Array(a)) => Ok(a),
        Some(Value::Null) => Ok(Vec::new()),
        _ => Err("the answer is not a list: nothing of it is shown".into()),
    }
}

fn emptied(v: Value) -> Value {
    let config_map = v["kind"] == "ConfigMap";
    match walk(v) {
        Value::Object(mut m) if config_map => {
            for k in ["data", "binaryData"] {
                if let Some(Value::Object(data)) = m.get(k) {
                    let sizes: Map<String, Value> = data.iter().map(|(k, v)| (k.clone(), json!(v.as_str().map_or(0, str::len)))).collect();
                    m.insert(k.into(), Value::Object(sizes));
                }
            }
            Value::Object(m)
        }
        other => other,
    }
}

fn walk(v: Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.into_iter().map(walk).collect()),
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(k, _)| !DROPPED.contains(&k.as_str()))
                .map(|(k, v)| {
                    let v = match (k.as_str(), v) {
                        ("annotations", Value::Object(a)) => Value::Object(a.into_iter().filter(|(k, _)| KEPT_ANNOTATIONS.contains(&k.as_str())).map(|(k, v)| (k, json!(cause(v.as_str().unwrap_or(""))))).collect()),
                        ("annotations", _) => Value::Null,
                        ("env", v) => env(v),
                        (_, v) => walk(v),
                    };
                    (k, v)
                })
                .collect(),
        ),
        other => other,
    }
}

/// A change cause without its values: the command line somebody ran, its quotes lost. What follows a `=` goes, whatever the name before it,
/// and so does the text after it up to the next option or `NAME=`: it may be the rest of a value with a space in it. A JSON text goes too.
pub fn cause(line: &str) -> String {
    let (mut out, mut hiding): (Vec<String>, bool) = (Vec::new(), false);
    for word in line.split_whitespace() {
        if let Some((name, _)) = word.split_once('=').filter(|(name, _)| !name.contains(['{', '[', '"'])) {
            hiding = true;
            out.push(format!("{name}={GONE}"));
        } else if word.starts_with(['{', '[']) {
            if !hiding {
                out.push(GONE.into());
            }
            hiding = true;
        } else if word.starts_with('-') || !hiding {
            hiding = false;
            out.push(word.to_string());
        }
    }
    out.join(" ")
}

/// Environment variables: each name with where its value comes from, never the value.
fn env(v: Value) -> Value {
    let Value::Array(vars) = v else { return Value::Null };
    let shown = vars.iter().map(|e| {
        let source = &e["valueFrom"];
        let of = |what: &str, r: &Value| format!("from {what} {}/{}", r["name"].as_str().unwrap_or("?"), r["key"].as_str().unwrap_or("?"));
        let from = if source["secretKeyRef"].is_object() {
            of(SECRET, &source["secretKeyRef"])
        } else if source["configMapKeyRef"].is_object() {
            of("configmap", &source["configMapKeyRef"])
        } else if source.is_object() {
            "from the pod itself".into()
        } else {
            format!("hidden, {} bytes", e["value"].as_str().map_or(0, str::len))
        };
        json!({"name": e["name"].as_str().unwrap_or("?"), "from": from})
    });
    Value::Array(shown.collect())
}

/// What stands for a removed value. Short: a longer word would look like a value to the patterns of `kagent_core::secrets`.
const GONE: &str = "***";

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

static ESCAPES: LazyLock<Regex> = LazyLock::new(|| re(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)?|\x1b."));
/// Each pattern keeps its first group, when it has one, and loses the rest.
static SECRETS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        // Headers, to the end of the line.
        re(r#"(?i)(\b(?:proxy-authorization|authorization|set-cookie|cookie|x-api-key|x-auth-token|x-amz-security-token)\\?["']?\s*[:=]).*"#),
        // `name=value` and `"name": "value"`, the name with any prefix or suffix, the value of any length and in any quotes; without
        // quotes up to the next space.
        re(r#"(?i)([\w.-]*(?:password|passwd|pwd|passphrase|token|secret|api[_-]?key|access[_-]?key|private[_-]?key|credential)[\w.-]*\\?["']?\s*[:=]\s*)(?:\\".*?(?:\\"|$)|"(?:[^"\\]|\\.)*"?|'[^']*'?|\S+)"#),
        // The same for `pass` as a whole part of a name (`SMTP_PASS`, `pass-db`), not in `bypass` or `compass`.
        re(r#"(?i)((?:\b|[\w.-]*[_.-])pass(?:[_.-][\w.-]*)?\\?["']?\s*[:=]\s*)(?:\\".*?(?:\\"|$)|"(?:[^"\\]|\\.)*"?|'[^']*'?|\S+)"#),
        // `--password value`.
        re(r"(?i)(--?[\w-]*(?:password|passwd|passphrase|token|secret|api-?key|access-?key)[\w-]*\s+)[^\s-]\S*"),
        re(r"(?i)(\bbearer\s+)[\w.~+/=-]{6,}"),
        re(r"(?i)(\bbasic\s+)[A-Za-z0-9+/=]{16,}"),
        // The user part of an address.
        re(r#"([a-zA-Z][a-zA-Z0-9+.-]*://)[^\s"'<>]*@"#),
        re(r"\beyJ[\w-]{5,}\.[\w-]+(?:\.[\w-]*)*"),
        re(r"\b(?:AIza[\w-]{20,}|gh[opusr]_\w{8,}|github_pat_\w{8,}|glpat-[\w-]{8,}|A[SK]IA[A-Z0-9]{12,}|xapp-[\w-]{8,}|K10[0-9a-f]{16,}::\S+)"),
    ]
});
static KEY_BEGIN: LazyLock<Regex> = LazyLock::new(|| re(r"-----BEGIN [A-Z0-9 ]+-----"));
static KEY_END: LazyLock<Regex> = LazyLock::new(|| re(r"-----END [A-Z0-9 ]+-----"));
/// A key block that never ends hides at most this many lines.
const KEY_LINES: usize = 200;

/// Escape sequences, control and hidden characters out: a secret with one in its middle is still one word after this.
fn stripped(raw: &str) -> String {
    ESCAPES.replace_all(raw, "").chars().filter_map(|c| if c.is_control() { Some(' ') } else { (!kagent_core::safety::hidden_char(c)).then_some(c) }).collect()
}

fn without_secrets(line: &str) -> String {
    let own = SECRETS.iter().fold(line.to_string(), |t, r| r.replace_all(&t, |c: &regex::Captures| format!("{}{GONE}", c.get(1).map_or("", |g| g.as_str()))).into_owned());
    kagent_core::secrets::scrub(&own)
}

/// The lines of a text without its secrets, a key block as one mark. Nothing is cut or fenced here.
pub fn lines(raw: &str) -> Vec<String> {
    let (mut out, mut inside) = (Vec::new(), 0usize);
    for line in raw.lines().map(stripped) {
        let mut rest = line.as_str();
        let mut shown = String::new();
        loop {
            if inside > 0 {
                match KEY_END.find(rest) {
                    Some(end) => {
                        rest = &rest[end.end()..];
                        inside = 0;
                    }
                    None => {
                        inside = (inside + 1) % (KEY_LINES + 1);
                        break;
                    }
                }
            }
            match KEY_BEGIN.find(rest) {
                Some(begin) => {
                    shown.push_str(&rest[..begin.start()]);
                    shown.push_str("[removed: key]");
                    rest = &rest[begin.end()..];
                    inside = 1;
                }
                None => {
                    shown.push_str(rest);
                    break;
                }
            }
        }
        if !shown.trim().is_empty() {
            out.push(without_secrets(&shown));
        }
    }
    out
}
