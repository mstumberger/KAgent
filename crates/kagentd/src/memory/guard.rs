//! The secret guard (memory.md section 4): `memory_save`, and the API with it, refuse
//! content that looks like a secret.

/// The error of a refused save.
pub const REFUSED: &str = "do not store secrets in memory";

/// What in `text` looks like a secret, or `None`: an API key, an AWS access key id, a GitHub or Slack token, a PEM block, a
/// named secret (`password: ...`) with 8 or more characters, or a run of 32 or more key-like characters outside a web
/// address. The rules are `kagent_core::secrets` (the task file and the recordings use them too).
///
/// The placeholders of a masked secret (`<redacted>`, `<redacted: secret>`) are taken out first: a text whose secrets were masked
/// (`password: <redacted>`) is no secret, and the placeholder must not trip the rule it stands for. Only the placeholder goes: a
/// secret next to one still reads as one.
///
/// A value after a `password:`/`token:`/`secret:`/`api_key:` marker that is a placeholder or a description (`<your-password-here>`,
/// `{{API_KEY}}`, `$GH_TOKEN`, a path) is taken out as well: it is no secret (`import::secret_shape`). After the core rules, a secret
/// named in a sentence ("the password is hunter22", `import::prose`) is one too (import.md section 10.4.1).
pub fn find_secret(text: &str) -> Option<&'static str> {
    let found = find_in(text);
    // Hidden characters inside a name or a token hide it from every rule: the text is judged again without them.
    if found.is_none() && text.chars().any(crate::import::instructions_prep::hidden_inside) {
        return find_in(&crate::import::instructions_prep::without_hidden(text)).map(|_| SECRET_WITH_HIDDEN);
    }
    found
}

/// The kind of a token with a known prefix of `import::redact` that the core rules do not name (`glpat-`, `hf_`, a Telegram token).
pub const KNOWN_TOKEN: &str = "a token with a known prefix";

/// The kind of a secret that hidden characters split.
pub const SECRET_WITH_HIDDEN: &str = "a secret split by hidden characters";

fn find_in(text: &str) -> Option<&'static str> {
    use std::sync::OnceLock;
    static PLACEHOLDER: OnceLock<regex::Regex> = OnceLock::new();
    static MARKED: OnceLock<regex::Regex> = OnceLock::new();
    let re = PLACEHOLDER.get_or_init(|| regex::Regex::new(r"<redacted(?::[^<>\n]*)?>").expect("a fixed pattern"));
    // The marker of `kagent_core::secrets`, with its value apart. An ASCII word boundary: it may match where the core's Unicode one
    // does not, which only takes out more values that are no secret (the core rules still judge each value).
    let marked = MARKED.get_or_init(|| regex::Regex::new(r"(?i)(?-u:\b)((?:password|token|secret|api[_-]?key)s?\s*[:=]\s*)(\S{8,})").expect("a fixed pattern"));
    let text = re.replace_all(text, "");
    let text = marked.replace_all(&text, |c: &regex::Captures| {
        // A quoted value is judged with its quotes, so never as one of the exempt shapes: `password: "swordfish"` stays refused.
        let value = c[2].trim_end_matches(['.', ',', ';']);
        if crate::import::secret_shape::not_a_secret(value) { c[1].to_string() } else { c[0].to_string() }
    });
    kagent_core::secrets::find_secret(&text)
        .or_else(|| crate::import::redact::known_token(&text).then_some(KNOWN_TOKEN))
        .or_else(|| crate::import::prose::finds(&text).then_some(SECRET_IN_PROSE))
}

/// The kind of a secret named in a sentence.
pub const SECRET_IN_PROSE: &str = "a password or token named in a sentence";

/// For the table of the tests: whether `find_secret` finds anything.
#[cfg(test)]
pub fn is_secret(text: &str) -> bool {
    find_secret(text).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten lines with a secret in them.
    const REFUSED_LINES: [&str; 10] = [
        "OpenAI key sk-abc123def456ghi789jkl012mno",
        "Anthropic key: sk-ant-api03-XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
        "AWS access key AKIAIOSFODNN7EXAMPLE",
        "GitHub token ghp_16CharactersXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
        concat!("Slack bot token xo", "xb-123456789012-1234567890123-AbCdEfGhIjKlMnOp"),
        "-----BEGIN RSA PRIVATE KEY-----",
        "wifi password: hunter2hunter2",
        "router token: 0123456789abcdef0123",
        "the disk id is a3f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c",
        "encoded: QmFzZTY0U3RyaW5nV2l0aExvbmdSdW5PZlNlY3JldA==",
    ];

    /// Six ordinary lines.
    const ORDINARY_LINES: [&str; 6] = [
        "the printer is in the hallway",
        "The router admin user is kagent-ro, read only.",
        "Backups run at 02:30 every night; the NAS is at 192.168.88.10.",
        "The task-list and the disk-usage notes are in ~/Documents.",
        "Ask before changing anything; the token bucket of the API is small.",
        "Docs: https://documentation.mikrotik.com/ReferenceDocumentation/ApiGuide",
    ];

    /// The table of memory.md section 10: 10 secret-like lines refused, 6 ordinary accepted.
    #[test]
    fn the_guard_table() {
        for line in REFUSED_LINES {
            assert!(is_secret(line), "refused: {line}");
        }
        for line in ORDINARY_LINES {
            assert!(!is_secret(line), "accepted: {line}");
        }
        assert!(!is_secret(""), "nothing is no secret");
    }

    /// Scenario S25 item 2, first half: an `sk-...` key is refused, and the error is the one of the spec.
    #[test]
    fn a_key_is_named_in_the_error() {
        assert_eq!(find_secret("the api key is sk-proj-0123456789abcdef"), Some("an API key"));
        assert_eq!(find_secret("Password = 0123456789abcdef0123"), Some("a password or token with its value"));
        assert_eq!(find_secret("-----BEGIN OPENSSH PRIVATE KEY-----"), Some("a private key block"));
        assert_eq!(find_secret("the printer is in the hallway"), None);
        assert_eq!(REFUSED, "do not store secrets in memory");
    }

    #[test]
    fn a_placeholder_of_a_masked_secret_is_no_secret_but_a_secret_next_to_one_is() {
        for masked in ["password: <redacted>", "API_KEY=<redacted: secret>", "use <redacted: secret> for the API and <redacted: KAgent API token> for KAgent", "token: <redacted>"] {
            assert!(!is_secret(masked), "{masked}");
        }
        for open in ["password: <redacted>hunter2hunter2", "password: hunter2hunter2 <redacted>", "sk-<redacted>abcdefghijklmnop", "<redacted> sk-abcdefghijklmnop"] {
            assert!(is_secret(open), "{open}");
        }
    }

    #[test]
    fn the_edges_of_the_rules() {
        // A key starts at a word boundary and has key characters after its mark. A hyphen or
        // an underscore follows "sk" (Stripe writes sk_live_ and sk_test_).
        for plain in ["ask-me anything", "the desk-lamp is off", "my sk- key", "risk-assessment done", "a xoxo at the end"] {
            assert!(!is_secret(plain), "{plain}");
        }
        for key in ["\"sk-0123456789abcdef\"", "(sk_live_0123456789)", "AKIAABCDEFGHIJKLMNOP", concat!("xo", "xp-1234567890-abcdefghij")] {
            assert!(is_secret(key), "{key}");
        }
        // A named secret needs 8 or more characters without a space after the mark.
        assert!(!is_secret("password: 1234"));
        assert!(!is_secret("the token: is in the keyring"));
        assert!(!is_secret("the tokenizer: BERT is slow"));
        assert!(is_secret("API_KEY=0123456789abcdef"));
        // A long run outside a web address counts; one inside does not. Links are safe to keep.
        assert!(is_secret("sha256: 63f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c7d9e"));
        assert!(!is_secret("(https://example.com/aVeryLongPathSegmentWithoutAnyPunctuationAtAll)"));
        assert!(!is_secret("see https://example.com/ReferenceDocumentation/GettingStarted/ApiGuide/v2"));
        // Short runs and ordinary identifiers do not: hyphens and underscores are not key characters here.
        assert!(!is_secret("session 550e8400-e29b-41d4-a716-446655440000 and commit 1a2b3c4"));
        assert!(!is_secret("kagent_memory_store_write_private_to_disk"));
    }
}
