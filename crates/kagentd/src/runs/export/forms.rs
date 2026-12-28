//! The written forms of a secret that `secrets::scrub` does not know (workflows.md section 33.4, security work). For the export only:
//! memory and recordings keep their own rule.

use std::sync::OnceLock;

use kagent_core::secrets::REMOVED;
use regex::Regex;

static RULES: OnceLock<Vec<(Regex, String)>> = OnceLock::new();

/// A name that says its value is a secret, as it stands inside a longer name (`DB_PASSWORD`, `clientSecret`).
const NAMES: &str = "password|passwd|token|secret|api[_-]?key";

fn rules() -> &'static [(Regex, String)] {
    RULES.get_or_init(|| {
        let rule = |pattern: String, with: String| (Regex::new(&pattern).expect("a valid pattern"), with);
        vec![
            // The user and password part of an address.
            rule(r#"([A-Za-z][A-Za-z0-9+.-]*://)[^/\s"'<>]*@"#.into(), format!("${{1}}{REMOVED}@")),
            rule(r#"(?:https?://)?hooks\.slack\.com/services/[^\s"'<>]+"#.into(), REMOVED.into()),
            rule(r"\b(?:glpat-[A-Za-z0-9_-]{8,}|github_pat_[A-Za-z0-9_]{8,}|gh[opsur]_[A-Za-z0-9]{8,}|AIza[A-Za-z0-9_-]{20,})".into(), REMOVED.into()),
            rule(r#"(?i)\bauthorization["']?\s*[:=]\s*["']?basic\s+\S+"#.into(), REMOVED.into()),
            rule(r"(?i)\bbearer\s+\S+".into(), REMOVED.into()),
            // A flag of a command and the word after it.
            rule(r"(?i)--[a-z0-9_-]*(?:password|passwd|token|secret|key)\s+[^\s-]\S*".into(), REMOVED.into()),
            // A name and its value: `DB_PASSWORD=...`, `"password": "..."`, `?access_token=...`.
            rule(format!(r#"(?i)[a-z0-9_-]*(?:{NAMES})s?["']?\s*[:=]\s*["']?\S{{4,}}"#), REMOVED.into()),
        ]
    })
}

/// `text` without the written forms.
pub fn without(text: &str) -> String {
    let mut out = text.to_string();
    for (pattern, with) in rules() {
        if pattern.is_match(&out) {
            out = pattern.replace_all(&out, with.as_str()).into_owned();
        }
    }
    out
}

/// What the name of a key says about its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Plain,
    /// The name says only `token`: a number or a boolean under it is a count or a flag.
    Token,
    Secret,
}

/// A key is judged by its normalised name: lower case, without `_` and `-`.
pub fn named(key: &str) -> Named {
    let name: String = key.chars().filter(|c| !matches!(c, '_' | '-')).collect::<String>().to_lowercase();
    if ["password", "passwd", "secret", "apikey"].iter().any(|n| name.contains(n)) {
        Named::Secret
    } else if name.contains("token") {
        Named::Token
    } else {
        Named::Plain
    }
}
