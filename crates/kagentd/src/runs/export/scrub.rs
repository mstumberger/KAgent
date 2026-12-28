//! The one way into the archive (workflows.md section 33.4, security work). The archive writer takes a `CleanPath` and a `Scrubbed`, and
//! only this module makes them, so no text, name or manifest reaches it without the scrub.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use kagent_core::secrets::{find_secret, scrub, REMOVED};
use regex::{Captures, Regex};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::forms::{self, Named};
use super::identity::{self, Identity};
use crate::runs::http::Redactor;

/// The bytes of a file that passed the scrub.
pub struct Scrubbed(Vec<u8>);

impl Scrubbed {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn digest(&self) -> Digest {
        Digest(Sha256::digest(&self.0).iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// The SHA-256 of a scrubbed file, for the manifest.
#[derive(Debug, Clone, Serialize)]
pub struct Digest(String);

/// A string that passed the scrub, for the manifest.
#[derive(Debug, Clone, Serialize)]
pub struct Clean(String);

/// A scrubbed relative path: nothing in it leads out of the archive's folder.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct CleanPath(String);

impl CleanPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path under the folder `top`.
    pub fn under(&self, top: &CleanPath) -> CleanPath {
        CleanPath(format!("{}/{}", top.0, self.0))
    }
}

/// The most characters of one part of a path.
const SEGMENT: usize = 40;
const PEM_BEGIN: &str = "-----BEGIN";
const PEM_END: &str = "-----END";

/// PEM blocks from the first line to the last; a block with no end goes to the end of the text, one with no first line from its start.
fn without_pem(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let begin = rest.find(PEM_BEGIN);
        let end = rest.find(PEM_END).filter(|end| begin.is_none_or(|b| *end < b));
        let Some(at) = end.or(begin) else { break };
        // The `-----` that closes the END line.
        let closed = |from: usize| rest[from..].find(PEM_END).map(|e| from + e + PEM_END.len()).and_then(|e| rest[e..].find("-----").map(|d| e + d + 5));
        let after = closed(at);
        match end {
            Some(_) => out.clear(),
            None => out.push_str(&rest[..at]),
        }
        out.push_str(REMOVED);
        rest = after.map_or("", |a| &rest[a..]);
    }
    out.push_str(rest);
    out
}

/// `secrets::scrub`, but a relative path with a file extension is judged part by part: its `/` would make one long run of it. The
/// shared rule does that only for a path that starts as one (`/`, `./`); a path with a part that looks like a secret goes to it whole.
fn scrub_keeping_paths(text: &str) -> String {
    static WORD: OnceLock<Regex> = OnceLock::new();
    static FILE: OnceLock<Regex> = OnceLock::new();
    let word = WORD.get_or_init(|| Regex::new(r"[A-Za-z0-9._~/+=-]+").expect("a valid pattern"));
    let file = FILE.get_or_init(|| Regex::new(r"^[^+=]*/[^/+=]+\.[A-Za-z][A-Za-z0-9]{0,7}$").expect("a valid pattern"));
    let mut kept: Vec<String> = Vec::new();
    let marked = word.replace_all(text, |c: &Captures| {
        let whole = &c[0];
        let path = whole.trim_end_matches('.');
        // `//...` is the rest of an address.
        if path.starts_with("//") || !file.is_match(path) || path.split('/').any(|part| find_secret(part).is_some()) {
            return whole.to_string();
        }
        kept.push(path.to_string());
        format!("\u{1}kept-path-{}\u{1}{}", kept.len() - 1, &whole[path.len()..])
    });
    put_back(&scrub(&marked), &kept)
}

/// The kept paths in the places of their marks, in one pass over the text: one pass per path would be quadratic.
pub(super) fn put_back(marked: &str, kept: &[String]) -> String {
    static MARK: OnceLock<Regex> = OnceLock::new();
    let mark = MARK.get_or_init(|| Regex::new("\u{1}kept-path-([0-9]+)\u{1}").expect("a valid pattern"));
    let path = |c: &Captures| c[1].parse().ok().and_then(|n: usize| kept.get(n)).cloned().unwrap_or_else(|| c[0].to_string());
    mark.replace_all(marked, path).into_owned()
}

/// The scrub over every string of a JSON value (object keys are done in `prepare`).
fn scrub_strings(v: &mut Value) {
    match v {
        Value::String(s) => *s = scrub_keeping_paths(s),
        Value::Array(a) => a.iter_mut().for_each(scrub_strings),
        Value::Object(o) => o.values_mut().for_each(scrub_strings),
        _ => {}
    }
}

/// A commit id or a content hash, cut to its short form: the scrub would remove the whole of it.
fn short_id(key: &str, v: &str) -> Option<String> {
    let id_key = matches!(key, "commit" | "sha" | "baseSha" | "hash") || key.ends_with("Hash");
    (id_key && matches!(v.len(), 40 | 64) && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v[..12].to_string())
}

/// The scrub of one export, and whether it removed anything since it was last asked.
pub struct Scrubber {
    redact: Option<Redactor>,
    /// Values that are removed wherever they stand (the key that signs the pins).
    exact: Vec<String>,
    identity: identity::Rules,
    removed: bool,
}

impl Scrubber {
    pub fn new(redact: Option<Redactor>, exact: Vec<String>) -> Self {
        Self { redact, exact: exact.into_iter().filter(|s| s.len() >= 8).collect(), removed: false, identity: identity::Rules::default() }
    }

    pub fn with_identity(mut self, identity: Identity) -> Self {
        self.identity = identity.rules();
        self
    }

    /// Everything known by its value or by the daemon, before the patterns.
    fn known(&self, text: &str) -> String {
        let mut out = without_pem(text);
        if let Some(redact) = &self.redact {
            out = redact(&out);
        }
        for secret in &self.exact {
            out = out.replace(secret.as_str(), REMOVED);
        }
        forms::without(&self.identity.without(&out))
    }

    fn string(&mut self, text: &str) -> String {
        let out = scrub_keeping_paths(&self.known(text));
        self.removed |= out != text;
        out
    }

    /// Whether something was removed since the last call.
    pub fn took_something(&mut self) -> bool {
        std::mem::take(&mut self.removed)
    }

    pub fn clean(&mut self, text: &str) -> Clean {
        Clean(self.string(text))
    }

    pub fn text(&mut self, text: &str) -> Scrubbed {
        Scrubbed(self.string(text).into_bytes())
    }

    pub fn json(&mut self, value: Value) -> serde_json::Result<Scrubbed> {
        let before = self.prepare(value, Named::Plain);
        let mut after = before.clone();
        scrub_strings(&mut after);
        self.removed |= after != before;
        Ok(Scrubbed(serde_json::to_vec_pretty(&after)?))
    }

    /// What `scrub_value` does not see: object keys, a value under a key that names a secret (at any depth and in an array under it), the
    /// word after a flag that names one, what the daemon knows by value. `under` is what the keys above say.
    fn prepare(&mut self, value: Value, under: Named) -> Value {
        match value {
            Value::String(s) if under != Named::Plain && !s.is_empty() => self.gone(),
            Value::Number(_) | Value::Bool(_) if under == Named::Secret => self.gone(),
            Value::String(s) => {
                let out = self.known(&s);
                self.removed |= out != s;
                Value::String(out)
            }
            Value::Array(a) => {
                let mut after_flag = false;
                Value::Array(
                    a.into_iter()
                        .map(|v| {
                            let secret = std::mem::replace(&mut after_flag, v.as_str().is_some_and(forms::is_flag));
                            match v.as_str() {
                                Some(_) if secret => self.gone(),
                                Some(s) => match forms::flag_with_value(s) {
                                    Some(out) => {
                                        self.removed = true;
                                        Value::String(out)
                                    }
                                    None => self.prepare(v, under),
                                },
                                None => self.prepare(v, under),
                            }
                        })
                        .collect(),
                )
            }
            Value::Object(o) => {
                // `{"name": "DB_PASSWORD", "value": "..."}`: the name says what the value is.
                let paired = ["name", "key"].iter().filter_map(|k| o.get(*k).and_then(Value::as_str)).map(forms::named).max();
                let members = o
                    .into_iter()
                    .map(|(k, v)| {
                        let mut under = under.max(forms::named(&k));
                        if k == "value" {
                            under = under.max(paired.unwrap_or(Named::Plain));
                        }
                        // An id is cut short only when nothing known stands in it.
                        let short = v.as_str().filter(|s| under == Named::Plain && self.known(s) == *s).and_then(|s| short_id(&k, s));
                        let v = match short {
                            Some(short) => Value::String(short),
                            None => self.prepare(v, under),
                        };
                        (self.string(&k), v)
                    })
                    .collect();
                Value::Object(members)
            }
            other => other,
        }
    }

    fn gone(&mut self) -> Value {
        self.removed = true;
        Value::String(REMOVED.into())
    }

    /// One part of a path: scrubbed, then only characters that cannot be a step out of the folder.
    fn segment(&mut self, raw: &str) -> String {
        let clean = self.string(raw);
        let safe: String = clean.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).take(SEGMENT).collect();
        if safe.chars().all(|c| c == '.') {
            "_".into()
        } else {
            safe
        }
    }

    /// The path of these parts, the last being `stem` and `extension`; a number is added when `taken` has it already.
    pub fn path(&mut self, folders: &[&str], stem: &str, extension: &str, taken: &mut BTreeSet<CleanPath>) -> CleanPath {
        let mut parts: Vec<String> = folders.iter().map(|f| self.segment(f)).collect();
        let stem = self.segment(stem);
        parts.push(String::new());
        let mut n = 1;
        loop {
            let number = if n == 1 { String::new() } else { format!("-{n}") };
            let last = parts.len() - 1;
            parts[last] = format!("{stem}{number}{extension}");
            let path = CleanPath(parts.join("/"));
            if taken.insert(path.clone()) {
                return path;
            }
            n += 1;
        }
    }

    /// The run's folder in the archive.
    pub fn folder(&mut self, name: &str) -> CleanPath {
        CleanPath(self.segment(name))
    }

    /// The manifest: its strings are `Clean`, `CleanPath` and `Digest` already, so it is only written out.
    pub fn manifest(manifest: &super::Manifest) -> serde_json::Result<Scrubbed> {
        Ok(Scrubbed(serde_json::to_vec_pretty(manifest)?))
    }

    /// The path of the manifest itself.
    pub fn manifest_path() -> CleanPath {
        CleanPath("manifest.json".into())
    }
}
