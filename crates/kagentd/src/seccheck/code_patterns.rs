//! The shapes of a secret in code (security-checks.md section 16.2, security work): the patterns of `import/redact.rs`, private key
//! blocks and named values of high variety. A value found here stays in memory: it has no `Debug`, and nothing but its fingerprint
//! and the name it is assigned to ever leaves the code checks.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use regex::Regex;

use crate::import::redact;

/// The least Shannon entropy, in bits per character, of a named value.
pub const ENTROPY_MIN: f64 = 3.0;
/// The shortest and the longest named value that is taken.
const VALUE_MIN: usize = 16;
const VALUE_MAX: usize = 512;
/// The longest name that is shown.
const NAME_MAX: usize = 64;

pub struct Hit {
    /// What is replaced, in the text that was scanned.
    pub range: Range<usize>,
    pub kind: &'static str,
    /// The name of a named value, in the text that was scanned.
    pub name: Option<Range<usize>>,
    /// The secret itself, as fingerprinted.
    pub value: String,
    /// It looks like an example by its own words.
    pub example: bool,
}

struct Named {
    quoted: Regex,
    /// The password of an address: up to the last `@` before a slash, white space or a quote.
    userinfo: Regex,
    /// A name, an optional type and what assigns, up to the end.
    before: Regex,
    bare: Regex,
    material: Regex,
}

fn named() -> &'static Named {
    static P: OnceLock<Named> = OnceLock::new();
    P.get_or_init(|| {
        // The name, an optional type (`const TOKEN: &str =`), then what assigns.
        const NAME: &str = r#"(?i)([A-Za-z0-9_.\-]*(?:password|passwd|secret|token|api[_\-]?key)[A-Za-z0-9_.\-]*)["']?(?:\s*:\s*&?'?[A-Za-z][A-Za-z ]{0,20})?\s*(?:=>|:=|=|:)\s*"#;
        let re = |tail: &str| Regex::new(&format!("{NAME}{tail}")).expect("a fixed pattern");
        Named {
            // With an escaped quote inside; else as it stands, for a text where a backslash at the end escapes nothing.
            quoted: re(r#"(?:"((?:\\.|[^"\\\s]){8,})"|"([^"\s]{16,})"|'((?:\\.|[^'\\\s]){8,})'|'([^'\s]{16,})')"#),
            userinfo: Regex::new(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s/:@]+:([^\s@/]+(?:@[^\s@/"'`]+)*)@"#).expect("a fixed pattern"),
            before: Regex::new(r#"([A-Za-z0-9_.\-]+)["']?(?:[ \t]*:[ \t]*&?'?[A-Za-z][A-Za-z ]{0,20})?[ \t]*(?:=>|:=|=|:)[ \t]*["']?$"#).expect("a fixed pattern"),
            bare: Regex::new(&format!(r"(?m){NAME}([A-Za-z0-9+/_\-=!@#$%^&*~.]{{16,}})(?:[ \t\r]*$|[ \t]+#)")).expect("a fixed pattern"),
            material: Regex::new(r"[A-Za-z0-9+/]{32,}").expect("a fixed pattern"),
        }
    })
}

pub fn entropy(value: &str) -> f64 {
    let mut counts: HashMap<u8, usize> = HashMap::new();
    value.bytes().for_each(|b| *counts.entry(b).or_default() += 1);
    let n = value.len() as f64;
    counts.values().map(|c| *c as f64 / n).map(|p| -p * p.log2()).sum()
}

/// A stand-in that is filled in elsewhere, never a value.
fn template(v: &str) -> bool {
    let wrapped = |a: &str, b: &str| v.starts_with(a) && v.ends_with(b);
    v.contains("${") || v.contains("{{") || v.contains("%s") || wrapped("<", ">") || wrapped("{", "}") || wrapped("%", "%")
        || v.strip_prefix('$').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        || v.chars().all(|c| matches!(c, 'x' | 'X' | '*' | '.' | '#' | '-' | '_'))
}

pub fn example(v: &str) -> bool {
    let low = v.to_ascii_lowercase();
    ["example", "sample", "dummy", "placeholder", "changeme", "change-me", "your-", "your_", "fake", "test"].iter().any(|w| low.contains(w))
        || ["password", "secret", "postgres", "admin", "root", "pass"].contains(&low.as_str())
}

/// A path or an address, not a key.
fn a_place(v: &str) -> bool {
    let ext = v.rsplit('.').next().is_some_and(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
    v.contains("://") || ["/", "./", "../", "~/"].iter().any(|p| v.starts_with(p)) || (v.contains('/') && v.contains('.') && ext)
}

/// A value after a name: varied enough, with a digit or a sign, and neither a template nor a place.
pub fn named_value(name: &str, v: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let about = ["url", "uri", "path", "file", "name", "field", "type", "id", "ref", "endpoint"].iter().any(|e| name.ends_with(e));
    !about && (VALUE_MIN..=VALUE_MAX).contains(&v.len()) && !template(v) && !a_place(v) && v.chars().any(|c| c.is_ascii_digit() || "!@#$%^&*+=".contains(c)) && entropy(v) >= ENTROPY_MIN
}

/// Where in `text` the name stands that the value at `at` is given to (`NAME = "`, `"name": '`, `const NAME: &str = "`), as far as it
/// is directly before it. One longer than `NAME_MAX` is no name, it is never cut; nor is the user of an address, which can be a key.
pub fn name_before(text: &str, at: usize) -> Option<Range<usize>> {
    // Few bytes are looked at, however long the line is.
    let from = (at.saturating_sub(2 * NAME_MAX)..=at).find(|i| text.is_char_boundary(*i))?;
    let name = named().before.captures(&text[from..at])?.get(1)?;
    let (start, end) = (from + name.start(), from + name.end());
    let cut = name.start() == 0 && from > 0;
    (!cut && name.len() <= NAME_MAX && !text[..start].ends_with("//")).then_some(start..end)
}

/// Every kind `scan` names.
const KINDS: [&str; 13] = ["private key", "known key", "API key", "GitHub token", "GitLab token", "Slack token", "AWS key id", "Google API key", "JWT", "bot token", "auth header", "URL password", "named value"];

/// What stands where a value was.
pub fn marker(kind: &str) -> String {
    format!("[secret: {kind}]")
}

/// `import::redact::secrets` around the markers of this module: it would read the word after `secret:` as a value. Only a marker of a
/// known kind, whole, is set aside; everything else is judged.
pub fn redact_keeping_markers(text: &str) -> String {
    let aside = |i: usize| format!("\u{1}{i}\u{1}");
    let held = KINDS.iter().enumerate().fold(text.replace('\u{1}', ""), |t, (i, kind)| t.replace(&marker(kind), &aside(i)));
    KINDS.iter().enumerate().fold(redact::secrets(&held), |t, (i, kind)| t.replace(&aside(i), &marker(kind)))
}

fn kind_of_prefix(v: &str) -> &'static str {
    let starts = |p: &[&str]| p.iter().any(|p| v.starts_with(p));
    match () {
        _ if starts(&["sk-", "sk_", "rk_"]) => "API key",
        _ if starts(&["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"]) => "GitHub token",
        _ if starts(&["glpat-"]) => "GitLab token",
        _ if starts(&["xox", "xapp-"]) => "Slack token",
        _ if starts(&["AKIA", "ASIA"]) => "AWS key id",
        _ if starts(&["AIza"]) => "Google API key",
        _ => "known key",
    }
}

/// The base name of a path, lower case.
fn base(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}

/// A lockfile holds hashes and addresses of packages: only keys of a known shape are looked for there.
fn lockfile(name: &str) -> bool {
    ["cargo.lock", "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "poetry.lock", "composer.lock", "gemfile.lock", "go.sum"].contains(&name)
}

/// A configuration file, where a value stands without quotes.
pub(super) fn configuration(name: &str) -> bool {
    name.starts_with(".env") || [".env", ".ini", ".conf", ".cfg", ".properties", ".yml", ".yaml", ".toml", ".sh"].iter().any(|e| name.ends_with(e))
}

/// Takes in the rest of the word a pattern stopped in, so no tail of a key stays beside the marker.
fn word_end(text: &str, mut end: usize) -> usize {
    let b = text.as_bytes();
    while b.get(end).is_some_and(|c| c.is_ascii_alphanumeric() || b"_-./+=".contains(c)) {
        end += 1;
    }
    end
}

/// Every secret of `text` (the text of the file `path`, or lines added to it), in the order of the patterns: where two overlap the
/// first one says what it is, and both are replaced.
pub fn scan(text: &str, path: &str) -> Vec<Hit> {
    let (fixed, bearer, _) = redact::shapes();
    let name = base(path);
    let mut out: Vec<Hit> = Vec::new();
    let mut add_named = |range: Range<usize>, name, kind, value: &str| {
        if !template(value) {
            out.push(Hit { range, kind, name, value: value.to_string(), example: example(value) });
        }
    };
    let mut add = |range, kind, value: &str| add_named(range, None, kind, value);
    for m in fixed[0].find_iter(text) {
        // The key material alone, so the same key shows as the same one however it is written.
        let body = m.as_str().split_once("KEY").map_or("", |(_, rest)| rest);
        let body = body.split("-----END").next().unwrap_or_default();
        if named().material.is_match(body) {
            let material: String = body.replace("\\n", "").replace("BLOCK", "").chars().filter(|c| c.is_ascii_alphanumeric() || "+/=".contains(*c)).collect();
            add(m.range(), "private key", &material);
        }
    }
    for (i, re) in fixed.iter().enumerate().skip(1) {
        if lockfile(&name) && i > 1 {
            continue;
        }
        // The word the last hit stopped in: a line can be one word with thousands of hits, and its end is looked for once.
        let mut word = 0..0;
        for m in re.find_iter(text) {
            if !word.contains(&m.end()) {
                word = m.end()..word_end(text, m.end());
            }
            let kind = match i {
                1 => kind_of_prefix(m.as_str()),
                2 => "JWT",
                _ => "bot token",
            };
            add(m.start()..word.end.max(m.end()), kind, m.as_str());
        }
    }
    if lockfile(&name) {
        return out;
    }
    for c in bearer.captures_iter(text) {
        let (all, before) = (c.get(0).expect("the match"), c.get(1).expect("group 1"));
        let value = &text[before.end()..all.end()];
        if value.len() >= 8 && value.chars().any(|c| c.is_ascii_digit()) && !value.starts_with('[') {
            add(before.end()..word_end(text, all.end()), "auth header", value);
        }
    }
    for c in named().userinfo.captures_iter(text) {
        let m = c.get(1).expect("group 1");
        // A template by its first part: what follows an `@` may be the text after the address.
        if !m.as_str().split('@').next().is_some_and(|first| first.contains(['{', '$', '<', '*'])) {
            add(m.range(), "URL password", m.as_str());
        }
    }
    let n = named();
    let bare = configuration(&name).then(|| n.bare.captures_iter(text));
    for c in n.quoted.captures_iter(text).chain(bare.into_iter().flatten()) {
        let Some(value) = (2..c.len()).find_map(|i| c.get(i)) else { continue };
        if named_value(&c[1], value.as_str()) {
            let name = c.get(1).map(|n| n.range()).filter(|n| n.len() <= NAME_MAX);
            add_named(value.range(), name, "named value", value.as_str());
        }
    }
    out
}
