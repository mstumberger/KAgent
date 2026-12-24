//! The text of an instruction file of another agent, made ready to show and to store (import.md section 10.4, 10.3). The text is
//! UNTRUSTED: it is data, never instructions. Pure: bytes in, a `Prepared` or a refusal out; nothing is read from a disk here.
//!
//! Order: not text -> refused; BOM, line ends and tabs normalised; secrets masked (the import's patterns, then the daemon's token); a
//! copy without hidden characters that would mask more refuses the file;
//! the memory guard runs on the result and a hit refuses the file; hidden characters made visible; the file's own frontmatter lifted
//! (listed, never stored as such); the `@` words found as text; the body cut to the memory cap with its cut line.

use chrono::NaiveDate;
use sha2::{Digest, Sha256};

use super::core::TokenRedactor;
use super::redact;
use crate::memory::MAX_BODY_CHARS;
use crate::skills_import::commands::{find_text_that_would_act, split};

/// A line of the preview, a frontmatter value, a path on the card: cut here.
pub const SHOWN: usize = 200;
/// Lines of the preview.
pub const PREVIEW_LINES: usize = 12;
/// The most a description keeps.
const DESCRIPTION: usize = 140;

/// What the card shows and what is stored for one file.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// The body of the memory: the header, `Applies to`, the text and the cut line; at most `MAX_BODY_CHARS` characters.
    pub body: String,
    /// The first lines of `text`, each cut.
    pub preview: Vec<String>,
    /// The `@` words (at most 20, each cut): text, never followed.
    pub refs: Vec<String>,
    /// The file's own frontmatter keys with their values as text: settings of the file KAgent does not use.
    pub frontmatter: Vec<(String, String)>,
    /// The value of `paths` (Claude rules) or `applyTo` (Copilot).
    pub applies_to: Option<String>,
    /// Lines of the file's text.
    pub lines: usize,
    /// Secrets masked, hidden characters made visible, characters left out by the cut.
    pub secrets: usize,
    pub hidden: usize,
    pub cut: usize,
}

/// `text` cut to `max` characters, with `...` when it was longer.
pub fn cut(text: &str, max: usize) -> String {
    let t: String = text.chars().take(max).collect();
    if text.chars().count() > max { format!("{t}...") } else { t }
}

/// `sha256:<64 hex>` of the raw bytes.
pub fn hash_of(bytes: &[u8]) -> String {
    format!("sha256:{}", hex(&Sha256::digest(bytes)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The first `n` hex characters of the sha256 of `text`.
pub fn hex_of(text: &str, n: usize) -> String {
    hex(&Sha256::digest(text.as_bytes()))[..n].to_string()
}

/// The refusal of a file with hidden characters inside a secret.
pub const HIDDEN: &str = "holds hidden characters inside a secret: KAgent keeps no secret in memory";

/// A hidden character (`kagent_core::safety::hidden_char`, what `shown` makes visible) that is no space: a line end or a tab
/// separates words and stays.
pub fn hidden_inside(c: char) -> bool {
    !c.is_whitespace() && kagent_core::safety::hidden_char(c)
}

/// `text` without the hidden characters that could join a word.
pub fn without_hidden(text: &str) -> String {
    text.chars().filter(|c| !hidden_inside(*c)).collect()
}

fn count(text: &str) -> usize {
    text.matches("<redacted").count()
}

/// A word for a memory name: lowercase letters and digits, the rest one hyphen, at most `max`; `x` when nothing is left.
pub fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.to_ascii_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' };
        if c == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(c);
    }
    out.truncate(max);
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "x".into() } else { out }
}

/// `<kind>[-<stem>]-<scope>-<6 hex>`: fits the memory rule and changes with the file's path and hash.
pub fn name_of(kind: &str, stem: Option<&str>, scope: &str, path: &str, hash: &str) -> String {
    let mut name = kind.to_string();
    if let Some(stem) = stem {
        name = format!("{name}-{}", slug(stem, 16));
    }
    format!("{name}-{}-{}", slug(scope, 24), hex_of(&format!("{path}\n{hash}"), 6))
}

/// The description of the memory: one line.
pub fn description_of(label: &str, shown_path: &str) -> String {
    cut(&format!("{label} instructions: {shown_path}"), DESCRIPTION).replace(['\n', '\r'], " ")
}

/// Make `bytes` ready. `shown_path` is the path with `~` for the home, hidden characters made visible and cut.
pub fn prepare(bytes: &[u8], label: &str, shown_path: &str, date: NaiveDate, token: Option<&TokenRedactor>) -> Result<Prepared, String> {
    if bytes.contains(&0) {
        return Err("not a text file".into());
    }
    let raw = std::str::from_utf8(bytes).map_err(|_| "not a text file".to_string())?;
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let raw = raw.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
    let before = count(&raw);
    let masked = redact::secrets(&raw);
    let masked = match token {
        Some(f) => f(&masked),
        None => masked,
    };
    let secrets = count(&masked).saturating_sub(before);
    // A hidden character inside a cue or a token (`pass` + U+200B + `word`) hides it from every rule: the text is masked again
    // without them, and when that copy finds more, the file is refused (import.md section 10.4.1). The reason names no content.
    let bare = without_hidden(&raw);
    if bare.len() != raw.len() && count(&redact::secrets(&bare)) > count(&redact::secrets(&raw)) {
        return Err(HIDDEN.into());
    }
    if let Some(kind) = crate::memory::find_secret(&masked) {
        return Err(format!("holds text that looks like a secret ({kind}) after masking: KAgent keeps no secret in memory"));
    }
    let hidden = masked.chars().filter(|c| *c != '\n' && kagent_core::safety::hidden_char(*c)).count();
    let visible = kagent_core::safety::shown(&masked, true);
    let (pairs, body) = split(&visible);
    let text = body.trim_matches('\n').trim_end().to_string();
    if text.trim().is_empty() {
        return Err("empty".into());
    }
    let applies_to = pairs.iter().find(|(k, _)| k == "paths" || k == "applyTo").map(|(_, v)| cut(v, SHOWN)).filter(|v| !v.is_empty());
    let frontmatter: Vec<(String, String)> = pairs.iter().map(|(k, v)| (cut(k, 60), cut(v, SHOWN))).collect();
    let (_, refs) = find_text_that_would_act(&text);
    let preview: Vec<String> = text.lines().take(PREVIEW_LINES).map(|l| cut(l, SHOWN)).collect();
    let (body, kept) = body_of(label, shown_path, date, &text, applies_to.as_deref(), !refs.is_empty());
    let cut_chars = text.chars().count() - kept;
    // The memory guard sees the header and the description as well (the path): a refusal now, never a failure at the import.
    let description = description_of(label, shown_path);
    if let Some(kind) = crate::memory::find_secret(&format!("{description}\n{body}")) {
        return Err(format!("holds text that looks like a secret ({kind}) in its path or text: KAgent keeps no secret in memory"));
    }
    Ok(Prepared { lines: text.lines().count(), body, preview, refs, frontmatter, applies_to, secrets, hidden, cut: cut_chars })
}

/// The body of the memory and how many characters of `text` it keeps.
fn body_of(label: &str, shown_path: &str, date: NaiveDate, text: &str, applies: Option<&str>, has_refs: bool) -> (String, usize) {
    let mut head = format!("Imported from {label}: {shown_path} ({date}).");
    if has_refs {
        head.push_str(" Lines with @ name other files: they were not read.");
    }
    if let Some(a) = applies {
        head.push_str(&format!("\nApplies to: {a}"));
    }
    head.push_str("\n\n");
    let total = text.chars().count();
    let room = MAX_BODY_CHARS.saturating_sub(head.chars().count());
    if total <= room {
        return (format!("{head}{text}"), total);
    }
    // The cut line is written for the largest count it can hold, so the whole body stays inside the cap.
    let line = |n: usize| format!("\n[cut: {n} characters; the whole file is {shown_path}]");
    let kept = room.saturating_sub(line(total).chars().count());
    let kept_text: String = text.chars().take(kept).collect();
    let kept_text = kept_text.trim_end();
    let kept = kept_text.chars().count();
    (format!("{head}{kept_text}{}", line(total - kept)), kept)
}
