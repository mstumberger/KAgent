//! The redactor of the token guard (token-guard.md section 3; security work): every credential KAgent knows, and recognisable parts of
//! one, taken out of a text before it is stored, shown or sent to a model.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;

use serde_json::Value;

use crate::agent::hooks::protect::{self, Credential};

mod kubeconfig;

/// One secret and the name that takes its place.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    pub label: String,
    pub value: String,
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({})", self.label)
    }
}

/// What a program is given for a key when it needs none: ordinary words, not secrets.
const PLACEHOLDERS: &[&str] = &["none", "null", "ollama", "local", "localhost", "lm-studio", "llama.cpp", "dummy", "placeholder", "unused", "empty", "no-key", "not-needed", "no-key-required", "sk-no-key-required"];

/// The name of the API token's place, the one the owner knows from before.
pub const API_TOKEN: &str = "KAgent API token";

/// A run of this many characters of a secret is hidden: half of it, at least 6 and at most 8.
fn run_length(len: usize) -> usize {
    (len / 2).clamp(6, 8)
}

/// What the known secrets are looked for with: every piece of `run_length` bytes of each, and the short ones whole.
#[derive(Default)]
pub struct Table {
    pieces: HashMap<usize, HashMap<Vec<u8>, usize>>,
    short: Vec<(String, usize)>,
    labels: Vec<String>,
}

impl Table {
    pub fn new(secrets: &[Secret]) -> Self {
        let mut out = Self::default();
        for s in secrets {
            let value = s.value.trim();
            let id = out.labels.len();
            out.labels.push(s.label.clone());
            match value.len() {
                _ if PLACEHOLDERS.contains(&value.to_lowercase().as_str()) => {}
                0..=3 => {}
                4..=5 => out.short.push((value.to_string(), id)),
                n => {
                    out.add(value.as_bytes(), run_length(n), id);
                    // A secret of several lines is met line by line, and with its line ends escaped.
                    let escaped = Value::from(value).to_string();
                    out.add(escaped.trim_matches('"').as_bytes(), run_length(n), id);
                    for form in encoded(value.as_bytes()) {
                        out.add(form.as_bytes(), 8, id);
                    }
                }
            }
        }
        out
    }

    fn add(&mut self, bytes: &[u8], n: usize, id: usize) {
        let pieces = self.pieces.entry(n).or_default();
        for w in bytes.windows(n) {
            // A piece of one repeated character (a rule of dashes, zeros) says nothing of the secret.
            if w.iter().any(|b| *b != w[0]) {
                pieces.entry(w.to_vec()).or_insert(id);
            }
        }
    }

    pub fn mask(&self, text: &str) -> String {
        let bytes = text.as_bytes();
        let mut hit: Vec<(usize, usize, usize)> = Vec::new();
        for (n, pieces) in self.pieces.iter().filter(|(_, p)| !p.is_empty()) {
            hit.extend(bytes.windows(*n).enumerate().filter_map(|(i, w)| pieces.get(w).map(|id| (i, i + n, *id))));
        }
        for (value, id) in &self.short {
            hit.extend(text.match_indices(value.as_str()).filter(|(i, v)| alone(text, *i, i + v.len())).map(|(i, v)| (i, i + v.len(), *id)));
        }
        if hit.is_empty() {
            return text.to_string();
        }
        hit.sort_unstable();
        let mut out = String::with_capacity(text.len());
        let (mut at, mut i) = (0, 0);
        while i < hit.len() {
            let (start, mut end, id) = hit[i];
            while i < hit.len() && hit[i].0 <= end {
                end = end.max(hit[i].1);
                i += 1;
            }
            // Never inside a character: the whole character goes.
            let (mut from, mut to) = (start.max(at), end);
            while !text.is_char_boundary(from) {
                from -= 1;
            }
            while !text.is_char_boundary(to) {
                to += 1;
            }
            out.push_str(&text[at..from.max(at)]);
            out.push_str(&format!("<redacted: {}>", self.labels[id]));
            at = to;
        }
        out.push_str(&text[at..]);
        out
    }
}

fn alone(text: &str, start: usize, end: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    !text[..start].chars().next_back().is_some_and(word) && !text[end..].chars().next().is_some_and(word)
}

/// The base64 (at each of its three alignments, both alphabets), hex and percent forms of a value.
fn encoded(value: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for shift in 0..3usize {
        let mut padded = vec![0u8; shift];
        padded.extend_from_slice(value);
        // Only whole groups: the characters that the neighbours of the value decide are left out.
        let whole = padded.len() / 3 * 3;
        let text = base64(&padded[..whole]);
        let text = text.get(if shift == 0 { 0 } else { 4 }..).unwrap_or("").to_string();
        out.push(text.replace('+', "-").replace('/', "_"));
        out.push(text);
    }
    let hex: String = value.iter().map(|b| format!("{b:02x}")).collect();
    out.push(hex.to_uppercase());
    out.push(hex);
    out.push(value.iter().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(b) { (*b as char).to_string() } else { format!("%{b:02X}") }).collect());
    out
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes.as_chunks::<3>().0.iter().flat_map(|c| [c[0] >> 2, (c[0] & 3) << 4 | c[1] >> 4, (c[1] & 15) << 2 | c[2] >> 6, c[2] & 63]).map(|i| SET[i as usize] as char).collect()
}

/// Values that are in no file: a secret read from or written to the desktop keyring is noted here the moment it passes.
static NOTED: RwLock<Vec<Secret>> = RwLock::new(Vec::new());

/// `value` is the secret itself, or a record (JSON) of which only the fields that hold a secret are noted.
pub fn note(label: &str, value: &str) {
    for value in values(value, Leaves::Named) {
        let secret = Secret { label: label.to_string(), value };
        let mut noted = NOTED.write().unwrap();
        if !noted.contains(&secret) {
            noted.push(secret);
        }
    }
}

/// `value` is the secret exactly as it is: nothing is read out of its shape (secret-request.md section 4).
pub fn note_raw(label: &str, value: &str) {
    let secret = Secret { label: label.to_string(), value: value.to_string() };
    let mut noted = NOTED.write().unwrap();
    if !value.is_empty() && !noted.contains(&secret) {
        noted.push(secret);
    }
}

/// Which texts of a JSON file are secrets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaves {
    /// Every one: the file holds nothing else (`mcp.secret`: the values of the variables and headers, whatever their names).
    All,
    /// Those whose key says so.
    Named,
}

/// The secrets in the text of a credential file: the text itself, or the values of a JSON text.
fn values(text: &str, which: Leaves) -> Vec<String> {
    let text = text.trim();
    let mut out = Vec::new();
    if text.contains("-----BEGIN ") {
        return private_keys(text);
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v @ (Value::Object(_) | Value::Array(_))) => leaves(&v, which == Leaves::All, which, &mut out),
        // An address and the secret for it, a line each (`jira.secret`; `user@host:secret` for some).
        _ if text.lines().count() > 1 && text.contains("://") => {
            let secret = |l: &str| l.split_once(':').filter(|(who, _)| who.contains('@')).map_or(l, |(_, s)| s).to_string();
            out.extend(text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("://")).map(secret));
        }
        _ if !text.is_empty() => out.push(text.to_string()),
        _ => {}
    }
    out
}

/// The private keys of a PEM text, without the lines that name them: those stand in every such file, and a certificate is public.
fn private_keys(text: &str) -> Vec<String> {
    let blocks = text.split("-----BEGIN ").skip(1).filter_map(|b| b.split_once("-----"));
    blocks.filter(|(label, _)| label.ends_with("PRIVATE KEY")).filter_map(|(_, rest)| rest.split("-----END").next()).map(|body| body.trim().to_string()).filter(|b| !b.is_empty()).collect()
}

/// Whether a field of this name holds a secret (the list of token-guard.md section 3).
fn secret_field(name: &str) -> bool {
    let k = name.to_lowercase();
    let about = ["ref", "type", "endpoint", "url", "uri", "name", "id"].iter().any(|end| k.ends_with(end));
    !about && (["token", "secret", "key", "password", "passwd", "passphrase", "credential", "authorization", "cookie", "hash"].iter().any(|w| k.contains(w)) || ["access", "refresh", "auth", "bearer", "pass", "pin"].contains(&k.as_str()))
}

fn leaves(v: &Value, wanted: bool, which: Leaves, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                leaves(v, which == Leaves::All || secret_field(k), which, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| leaves(v, wanted, which, out)),
        Value::String(s) if wanted => {
            let s = s.trim();
            let s = ["Bearer ", "Basic ", "Token "].iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s);
            // An address or a path in the file is no secret, and hiding it would hide much of any output.
            if s.len() >= 6 && !s.contains("://") && !s.starts_with('/') && !s.starts_with("~/") {
                out.push(s.to_string());
            }
        }
        _ => {}
    }
}

type Stamp = (PathBuf, Option<(SystemTime, u64)>);

#[derive(Default)]
struct Cache {
    files: Vec<Stamp>,
    from_files: Vec<Secret>,
    others: Vec<Secret>,
    table: Arc<Table>,
}

/// The daemon's redactor: the credential files (read again when one changes), what `others` gives now (the provider keys in memory) and
/// what was noted.
pub struct Masker {
    files: fn() -> Vec<Credential>,
    others: Box<dyn Fn() -> Vec<Secret> + Send + Sync>,
    cache: Mutex<Cache>,
}

impl Masker {
    pub fn new(others: impl Fn() -> Vec<Secret> + Send + Sync + 'static) -> Self {
        Self { files: protect::credentials, others: Box::new(others), cache: Mutex::default() }
    }

    pub fn mask(&self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        self.table().mask(text)
    }

    fn table(&self) -> Arc<Table> {
        let known = (self.files)();
        let files: Vec<Stamp> = known.iter().map(|c| (c.path.clone(), std::fs::metadata(&c.path).ok().and_then(|m| Some((m.modified().ok()?, m.len()))))).collect();
        let mut others = (self.others)();
        others.extend(NOTED.read().unwrap().iter().cloned());
        let mut cache = self.cache.lock().unwrap();
        let changed = cache.files != files;
        if changed {
            cache.from_files = known.iter().flat_map(|c| of_file(&c.path, c.what)).collect();
            cache.files = files;
        }
        if changed || cache.others != others {
            // The token's own name first, when a value is known twice.
            let all: Vec<Secret> = others.iter().chain(&cache.from_files).cloned().collect();
            cache.table = Arc::new(Table::new(&all));
            cache.others = others;
        }
        cache.table.clone()
    }
}

fn of_file(path: &Path, what: &str) -> Vec<Secret> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let which = match name {
        // Records, not secrets: the files are refused, their words are not hidden everywhere.
        "projects.json" | "remote-devices.json" => return Vec::new(),
        n if n.starts_with("tracker.sqlite") => return Vec::new(),
        n if n.ends_with(".json") || n == "mcp-oauth.secret" => Leaves::Named,
        _ => Leaves::All,
    };
    let label = if name == "token" && what == "KAgent's own access token" { API_TOKEN } else { what };
    // A credential is short; a huge file is something else.
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => {}
        _ => return Vec::new(),
    }
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let values = if what == protect::kube::WHAT { kubeconfig::secrets(&text) } else { values(&text, which) };
    values.into_iter().map(|value| Secret { label: label.to_string(), value }).collect()
}

/// Every text of a JSON value through `f` (the input of a call in the audit log).
pub fn value(v: &Value, f: &dyn Fn(&str) -> String) -> Value {
    match v {
        Value::String(s) => Value::String(f(s)),
        Value::Array(a) => Value::Array(a.iter().map(|v| value(v, f)).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), value(v, f))).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_kube;
