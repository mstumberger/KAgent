//! A secret NAMED in a sentence (import.md section 10.4.1): "the password is hunter22", "my token: a1b2c3d4", "geslo je Kr4ljica",
//! `"api_key": "abc123def"`. A cue word, then within a short window on the same line a connector, then the value; the value is
//! replaced by `<redacted>` when its shape is a secret's (`secret_shape`), the cue and the connector stay.
//!
//! Linear: one `regex` pass finds the cues; each cue looks at a bounded window and the scan goes on after its value.

use std::sync::OnceLock;

use regex::Regex;

use super::secret_shape::{is_secret, Cue};

/// What replaces a value.
pub const MASK: &str = "<redacted>";
/// Closing marks right after a cue (`**Password**:`, `"token":`).
const MARKS: usize = 4;
/// Plain words between a cue and its connector, each at most `WORD` characters, all of them within `WINDOW` bytes.
const FILLERS: usize = 4;
const WORD: usize = 20;
const WINDOW: usize = 48;
/// The longest quoted value, in bytes.
const QUOTED: usize = 128;
/// The longest unquoted value judged by its shape, in bytes; a longer word is masked whole.
const UNQUOTED: usize = 256;

// The cost counter of the tests (`cost_tests.rs`): the hand loops below add the bytes they look at. The `regex` pass that finds the
// cues is linear by the crate's own guarantee and is not counted.
#[cfg(test)]
thread_local! {
    static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bytes the hand loops have looked at on this thread.
#[cfg(test)]
pub fn looked() -> usize {
    LOOKED.with(|c| c.get())
}

fn look(n: usize) {
    #[cfg(test)]
    LOOKED.with(|c| c.set(c.get() + n));
    #[cfg(not(test))]
    let _ = n;
}

fn cues() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)(?:pass(?:word|wd|phrase)|pwd|secret[ _-]?key|api[ _-]?key|access[ _-]?key|private[ _-]?key|secret|token|bearer",
            r"|credential|pin|gesl(?:om|o|a|u|i)|[žz]eton(?:om|a|u|i)?|klju[čc](?:em|a|u|i)?)s?",
        ))
        .expect("a fixed pattern")
    })
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn kind(cue: &str) -> Cue {
    let low = cue.to_lowercase();
    if low.starts_with("pass") || low.starts_with("pwd") || low.starts_with("gesl") {
        Cue::Password
    } else if low.starts_with("pin") {
        Cue::Pin
    } else {
        Cue::Other
    }
}

/// The length of a connector at `i` and whether it is a word (`is`, `je`: a sentence), or `None`.
fn connector(text: &str, i: usize) -> Option<(usize, bool)> {
    let rest = &text[i..];
    look(rest.len().min(3));
    for sym in [":=", "->", "=>", ":", "="] {
        if rest.starts_with(sym) {
            return Some((sym.len(), false));
        }
    }
    for w in ["is", "was", "are", "je"] {
        if rest.get(..w.len()).is_some_and(|h| h.eq_ignore_ascii_case(w)) && !rest[w.len()..].starts_with(word_char) {
            return Some((if rest[w.len()..].starts_with(':') { w.len() + 1 } else { w.len() }, true));
        }
    }
    None
}

/// The length of the plain word at `i` (letters only, at most `WORD`), or `None`.
fn filler(text: &str, i: usize) -> Option<usize> {
    let mut n = 0;
    let mut len = 0;
    for c in text[i..].chars() {
        if !c.is_alphabetic() {
            break;
        }
        n += 1;
        len += c.len_utf8();
        if n > WORD {
            look(len);
            return None;
        }
    }
    look(len + 1);
    (n > 0 && !text[i + len..].starts_with(|c: char| c.is_alphanumeric() || c == '_')).then_some(len)
}

fn spaces(text: &str, mut i: usize) -> usize {
    let from = i;
    while text[i..].starts_with([' ', '\t']) {
        i += 1;
    }
    look(i - from + 1);
    i
}

/// Where the value of the cue that ends at `end` starts and whether the connector was a word, or `None` when no connector is in the
/// window.
fn value_start(text: &str, end: usize, bearer: bool) -> Option<(usize, bool)> {
    let mut i = end;
    for _ in 0..MARKS {
        look(1);
        if !text[i..].starts_with(['*', '_', '"', '\'', '`', ')', ']']) {
            break;
        }
        i += 1;
    }
    let limit = end + WINDOW;
    for step in 0..=FILLERS {
        i = spaces(text, i);
        if i >= text.len() || i > limit || text[i..].starts_with('\n') {
            return None;
        }
        if let Some((n, word)) = connector(text, i) {
            return Some((i + n, word));
        }
        if step == FILLERS {
            return None;
        }
        match filler(text, i) {
            Some(n) => i += n,
            None if bearer && step == 0 && i > end => return Some((i, false)),
            None => return None,
        }
    }
    None
}

/// The value at `start`: its span, whether it was quoted, and whether it is a word longer than `UNQUOTED` (a secret by its length:
/// its end is found once and the scan goes on after it, so the work stays linear).
fn value_at(text: &str, start: usize) -> Option<(usize, usize, bool, bool)> {
    let i = spaces(text, start);
    let rest = &text[i..];
    if let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) {
        let inner = &rest[1..];
        let close = inner.char_indices().take_while(|(k, c)| *k <= QUOTED && *c != '\n').find(|(_, c)| *c == q).map(|(k, _)| k);
        look(close.map_or(QUOTED, |k| k + 1).min(inner.len()));
        if let Some(k) = close {
            return (k > 0).then_some((i + 1, i + 1 + k, true, false));
        }
    }
    let near = rest.char_indices().take_while(|(k, _)| *k <= UNQUOTED).find(|(_, c)| c.is_whitespace()).map(|(k, _)| k);
    look(near.map_or(UNQUOTED, |k| k + 1).min(rest.len()));
    let (len, long) = match near {
        Some(k) => (k, false),
        None if rest.len() <= UNQUOTED => (rest.len(), false),
        None => {
            let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
            look(len);
            (len, true)
        }
    };
    // One sentence end stays outside the mask; any other closing mark may be part of the secret and is masked with it.
    let word = rest[..len].strip_suffix(['.', ',']).unwrap_or(&rest[..len]);
    let word_start = word.len() - word.trim_start_matches(['"', '\'', '`', '(']).len();
    (word.len() > word_start).then_some((i + word_start, i + word.len(), false, long))
}

/// `text` with every secret named in a sentence masked.
pub fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut next = 0;
    for m in cues().find_iter(text) {
        let (s, e) = (m.start(), m.end());
        look(2);
        if s < next || text[..s].ends_with(word_char) || text[e..].starts_with(word_char) {
            continue;
        }
        next = e;
        let bearer = m.as_str().get(..6).is_some_and(|h| h.eq_ignore_ascii_case("bearer"));
        let Some((vs, sentence)) = value_start(text, e, bearer) else { continue };
        let Some((a, b, quoted, long)) = value_at(text, vs) else { continue };
        let value = &text[a..b];
        // A word that ends with a connector is the next name, not a value (`password: token: Xk9ab1`).
        let key = !quoted && value.ends_with([':', '=']);
        // A value judged no secret is looked into again: a cue inside it is judged on its own (`next` stays at the cue's end).
        if !long && (key || value.starts_with("<redacted") || !is_secret(value, kind(m.as_str()), quoted, sentence)) {
            continue;
        }
        out.push_str(&text[copied..a]);
        out.push_str(MASK);
        copied = b;
        next = b;
    }
    out.push_str(&text[copied..]);
    out
}

/// Whether `text` names a secret in a sentence that `mask` would take out.
pub fn finds(text: &str) -> bool {
    mask(text) != text
}
