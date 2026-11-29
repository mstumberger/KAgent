//! What looks like a secret in a text (the rules of the memory guard, memory.md section 4): an API key, an AWS access key id, a
//! GitHub or Slack token, a PEM block, a named secret (`password: ...`) followed by 8 or more characters without a space, and a
//! run of 32 or more key-like characters outside a web address. The memory guard refuses a save with it; the task file and the
//! recordings (agent-loop.md E.1 and G.1) replace it with `[removed]`.

use std::sync::OnceLock;

use regex::Regex;

static MARKERS: OnceLock<Regex> = OnceLock::new();
static RUN: OnceLock<Regex> = OnceLock::new();
static URL: OnceLock<Regex> = OnceLock::new();

/// What replaces a secret.
pub const REMOVED: &str = "[removed]";

fn markers() -> &'static Regex {
    MARKERS.get_or_init(|| {
        Regex::new(r"(?i)\b(?:sk[-_][a-z0-9_-]{8,}|akia[a-z0-9]{8,}|ghp_[a-z0-9]{8,}|xox[abprs]-[a-z0-9-]{8,}|(?:password|token|secret|api[_-]?key)s?\s*[:=]\s*\S{8,})|-----BEGIN")
            .expect("a valid pattern")
    })
}

fn run() -> &'static Regex {
    RUN.get_or_init(|| Regex::new(r"[A-Za-z0-9+/=]{32,}").expect("a valid pattern"))
}

fn url() -> &'static Regex {
    URL.get_or_init(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.-]*://").expect("a valid pattern"))
}

fn label(found: &str) -> &'static str {
    let found = found.to_ascii_lowercase();
    if found.starts_with("sk") {
        "an API key"
    } else if found.starts_with("akia") {
        "an AWS access key id"
    } else if found.starts_with("ghp_") {
        "a GitHub token"
    } else if found.starts_with("xox") {
        "a Slack token"
    } else if found.starts_with("-----begin") {
        "a private key block"
    } else {
        "a password or token with its value"
    }
}

/// A token that is a long key-like run and no web address.
fn key_like(token: &str) -> bool {
    let bare = token.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    !url().is_match(bare) && run().is_match(token)
}

/// What in `text` looks like a secret, or `None`.
pub fn find_secret(text: &str) -> Option<&'static str> {
    if let Some(found) = markers().find(text) {
        return Some(label(found.as_str()));
    }
    text.split_whitespace().any(key_like).then_some("a long run of key-like characters")
}

/// `text` with everything that looks like a secret replaced by `[removed]` (a marker with its value, a key-like word).
pub fn scrub(text: &str) -> String {
    let text = markers().replace_all(text, REMOVED);
    let mut out = String::with_capacity(text.len());
    let mut rest: &str = &text;
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        out.push_str(&if key_like(word) { REMOVED.to_string() } else { word.to_string() });
        let spaces = tail.len() - tail.trim_start().len();
        out.push_str(&tail[..spaces]);
        rest = &tail[spaces..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_found_and_removed() {
        for line in ["OpenAI key sk-abc123def456ghi789jkl012mno", "router token: 0123456789abcdef0123", "-----BEGIN RSA PRIVATE KEY-----", "the id is a3f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c"] {
            assert!(find_secret(line).is_some(), "found: {line}");
            let clean = scrub(line);
            assert!(clean.contains(REMOVED) && find_secret(&clean).is_none(), "removed: {line} -> {clean}");
        }
    }

    #[test]
    fn an_ordinary_text_is_left_alone() {
        for line in ["the printer is in the hallway", "Docs: https://documentation.mikrotik.com/ReferenceDocumentation/ApiGuide", "read_file /etc/fstab: ok - 3 lines\nsecond line"] {
            assert_eq!(scrub(line), line);
            assert!(find_secret(line).is_none());
        }
    }
}
