//! Whether a value after a secret's name is a secret (import.md section 10.4.1): judged by its SHAPE, never by a dictionary. A
//! placeholder (`<token>`, `{{API_KEY}}`, `$VAR`, `xxx`, `changeme`, `your-token-here`) and a description (a path, an environment
//! variable NAME, an address without a password, a plain word of a sentence) are no secret. When unsure, the answer is "a secret":
//! a value the memory guard's own rules find is always one.

/// The kind of name a value follows: a password takes digits only, a pin is digits only, the rest (token, key) never is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Password,
    Pin,
    Other,
}

/// The fewest characters of a secret's value (a pin: 4 digits).
pub const MIN: usize = 6;

/// Words a placeholder is, or starts or ends with.
const FILLERS: [&str; 6] = ["changeme", "change-me", "example", "placeholder", "dummy", "redacted"];

/// Characters inside `<...>`, `{...}`, `[...]` and `%...%` placeholders.
fn placeholder_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '.' | '-')
}

/// A placeholder: brackets around a name, a variable reference, a run of x or stars, a filler word, `your-...`.
pub fn is_placeholder(v: &str) -> bool {
    let wrapped = |open: &str, close: &str| {
        v.len() > open.len() + close.len()
            && v.starts_with(open)
            && v.ends_with(close)
            && v[open.len()..v.len() - close.len()].chars().all(placeholder_char)
    };
    if wrapped("{{", "}}") || wrapped("<", ">") || wrapped("{", "}") || wrapped("[", "]") || wrapped("%", "%") || wrapped("${", "}") {
        return true;
    }
    if let Some(name) = v.strip_prefix('$') {
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit()) {
            return true;
        }
    }
    if !v.is_empty() && v.chars().all(|c| matches!(c, 'x' | 'X' | '*' | '.' | '#' | '-' | '_' | '…')) {
        return true;
    }
    let low = v.to_lowercase();
    if FILLERS.iter().any(|f| low == *f || low.starts_with(f) || low.ends_with(f)) {
        return true;
    }
    (low.starts_with("your-") || low.starts_with("your_")) && low.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A path (`/`, `~/`, `./`, `../`) of plain characters only: no `=`, `:` or `@` that could carry a secret along.
fn is_path(v: &str) -> bool {
    (v.starts_with('/') || v.starts_with("~/") || v.starts_with("./") || v.starts_with("../"))
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '~'))
}

/// An environment variable NAME: capitals and digits with at least one `_` (`GH_TOKEN`).
fn is_env_name(v: &str) -> bool {
    v.starts_with(|c: char| c.is_ascii_uppercase()) && v.contains('_') && v.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// A part of 16 or more characters with both a letter and a digit: what a token in an address looks like.
fn long_mixed(part: &str) -> bool {
    part.chars().count() >= 16 && part.chars().any(|c| c.is_alphabetic()) && part.chars().any(|c| c.is_ascii_digit())
}

/// An address without a password in it (the userinfo rule of `redact` takes that one) and without a part that looks like a token:
/// a webhook address (`.../services/T.../B.../<token>`) IS the secret.
fn is_address(v: &str) -> bool {
    let low = v.to_ascii_lowercase();
    (low.starts_with("http://") || low.starts_with("https://")) && !v.contains('@') && !v.split(['/', '?', '&', '=', '#']).any(long_mixed)
}

/// A plain word of a sentence: letters, with `-` or `'` inside.
fn is_word(v: &str) -> bool {
    v.starts_with(char::is_alphabetic) && v.ends_with(char::is_alphabetic) && v.chars().all(|c| c.is_alphabetic() || c == '-' || c == '\'')
}

/// Code that names where a value comes from: an identifier with `_`, `.` or `::` and no digit (`process.env.API_KEY`), or a call or
/// index of one (`get_token()`, `os.environ['TOKEN']`).
fn is_code(v: &str) -> bool {
    let head = v.split(['(', '[']).next().unwrap_or("");
    let called = head.len() < v.len();
    head.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && head.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '.' | ':'))
        && (called || head.contains(['_', '.', ':']))
}

/// Whether `value` after `NAME=` or `name:` (the key-value rules of `redact` and the memory guard) is no secret: ONLY the exempt shapes
/// of the spec (a placeholder, `$VAR`, an environment variable name, a path, an address without a token in it), and no known token.
/// A plain word and code are NOT exempt here: `DB_PASSWORD=postgres` is a password.
pub fn not_a_secret(value: &str) -> bool {
    !super::redact::known_secret(value) && (is_placeholder(value) || is_path(value) || is_env_name(value) || is_address(value))
}

/// Whether `value` after a name of kind `cue` is a secret to mask. `quoted`: it stood in quotes or backticks. `sentence`: the
/// connector was a word (`is`, `was`, `are`, `je`): only then is a plain word or code a description and not a value.
pub fn is_secret(value: &str, cue: Cue, quoted: bool, sentence: bool) -> bool {
    if value.is_empty() {
        return false;
    }
    if super::redact::known_secret(value) {
        return true;
    }
    let digits = value.chars().all(|c| c.is_ascii_digit());
    if cue == Cue::Pin {
        return digits && (4..=12).contains(&value.len());
    }
    if value.chars().count() < MIN || is_placeholder(value) || is_path(value) || is_env_name(value) || is_address(value) {
        return false;
    }
    if is_word(value) || is_code(value) {
        return quoted || !sentence;
    }
    if digits {
        return cue == Cue::Password;
    }
    // A version, a date, a time, an address of digits.
    if value.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | ',' | '-' | '_')) {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_not_secrets() {
        for v in ["<token>", "<your-password-here>", "{{API_KEY}}", "{token}", "[TOKEN]", "%APPDATA%", "$GH_TOKEN", "${GH_TOKEN}", "xxxxxxxx", "********", "...", "changeme", "CHANGEME123", "example-key", "my-example", "placeholder", "your-token-here", "your_api_key"] {
            assert!(is_placeholder(v), "{v}");
            assert!(!is_secret(v, Cue::Other, false, false) && !is_secret(v, Cue::Password, true, true), "{v}");
            assert!(not_a_secret(v), "{v}");
        }
    }

    #[test]
    fn paths_names_and_addresses_are_exempt_everywhere() {
        for v in ["~/.config/gh/hosts.yml", "/run/secrets/db", "./secret.txt", "GH_TOKEN", "OPENAI_API_KEY", "https://github.com/settings/tokens"] {
            assert!(not_a_secret(v) && !is_secret(v, Cue::Other, false, false), "{v}");
        }
    }

    #[test]
    fn a_word_or_code_is_a_description_only_in_a_sentence_and_unquoted() {
        for v in ["rotated", "stored", "auto-generated", "OpenAI's", "Required", "process.env.API_KEY", "get_token(", "os.environ['TOKEN'", "std::env::var("] {
            assert!(!is_secret(v, Cue::Other, false, true), "a sentence: {v}");
            assert!(is_secret(v, Cue::Other, false, false) && is_secret(v, Cue::Other, true, true), "a key-value form or quoted: {v}");
            assert!(!not_a_secret(v), "never exempt after NAME= or name: {v}");
        }
    }

    #[test]
    fn a_webhook_address_is_a_secret() {
        let slack = format!("https://hooks.slack.com/services/T00000000/B00000000/{}", "Fk9".repeat(8));
        let discord = format!("https://discord.com/api/webhooks/123456789012345678/{}", "Fk9".repeat(23));
        let query = format!("https://example.com/hook?key={}", "Fk9".repeat(6));
        for v in [slack, discord, query] {
            assert!(!not_a_secret(&v) && is_secret(&v, Cue::Other, false, true), "a token in an address");
        }
    }

    #[test]
    fn a_placeholder_shape_cannot_carry_a_secret_along() {
        // Characters a secret needs are outside the placeholder and path shapes, and the guard's own rules win.
        for v in ["{{x}}password=hunter2hunter2", "/x/password=abc12345xyz", "$HOME/token:abc123", "<a@b>", "your-token-sk-abcdefghijklmnopqrstuvwx"] {
            assert!(!not_a_secret(v), "{v}");
        }
        assert!(is_secret("example-sk-abcdefghijklmnopqrstuvwx", Cue::Other, false, true));
    }

    #[test]
    fn the_shape_of_a_secret() {
        for (v, cue, q) in [("hunter2", Cue::Password, false), ("Kr4ljica", Cue::Password, false), ("a1b2c3", Cue::Other, false), ("swordfish", Cue::Other, true), ("123456", Cue::Password, false), ("4821", Cue::Pin, false), ("p@ss!word", Cue::Password, false)] {
            assert!(is_secret(v, cue, q, true), "{v}");
        }
        for (v, cue) in [("hunt2", Cue::Password), ("100000", Cue::Other), ("1234", Cue::Password), ("v1", Cue::Other), ("2026-12-24", Cue::Other), ("10.0.0.1", Cue::Password), ("12:30:00", Cue::Other), ("abcd", Cue::Pin), ("1234567890123", Cue::Pin), ("swordfish", Cue::Password)] {
            assert!(!is_secret(v, cue, false, true), "{v}");
        }
    }
}
