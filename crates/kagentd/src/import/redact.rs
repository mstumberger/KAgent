//! Secrets in imported text (import.md section 3): the keys and tokens that are in a transcript because a command printed them or
//! the owner pasted them. They are replaced before anything is stored. The daemon's own token goes through its redactor as well.

use std::sync::OnceLock;

use regex::{Captures, Regex};

use super::{prose, secret_shape};

fn patterns() -> &'static (Vec<Regex>, Regex, Regex, Regex) {
    static P: OnceLock<(Vec<Regex>, Regex, Regex, Regex)> = OnceLock::new();
    P.get_or_init(|| {
        let fixed = [
            r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|$)",
            // Widely documented prefixes (import.md section 10.4.1): masked without a name before them.
            concat!(
                r"\b(?:sk-[A-Za-z0-9_\-]{20,}|[sr]k_(?:live|test)_[A-Za-z0-9]{16,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}",
                r"|xox[abprs]-[A-Za-z0-9\-]{10,}|xapp-[A-Za-z0-9\-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[0-9A-Za-z_\-]{35}|glpat-[A-Za-z0-9_\-]{20,}",
                r"|hf_[A-Za-z0-9]{34}|npm_[A-Za-z0-9]{36}|pypi-AgE[A-Za-z0-9_\-]{50,})",
            ),
            r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
            // A Telegram bot token: the bot's id, a colon, 35 characters (also inside `.../bot<token>/...`).
            r"[0-9]{8,10}:[A-Za-z0-9_\-]{35,}",
        ];
        (
            fixed.iter().map(|p| Regex::new(p).expect("a fixed pattern")).collect(),
            Regex::new(r#"(?i)(authorization:\s*(?:bearer|basic)\s+)[^\s"']+"#).expect("a fixed pattern"),
            Regex::new(r#"(?i)\b([A-Za-z0-9_]*(?:key|token|secret|password|passwd)[A-Za-z0-9_]*)(\s*[=:]\s*)(["']?)([^\s"']{8,})"#).expect("a fixed pattern"),
            // The password of an address: `scheme://user:password@host`.
            Regex::new(r"(?i)\b([a-z][a-z0-9+.-]*://[^\s/:@]+:)([^\s@/]+)@").expect("a fixed pattern"),
        )
    })
}

/// The patterns by themselves, for the code check (security-checks.md section 16.2): a private key block, the known prefixes, a JWT, a
/// Telegram token; then `Authorization:` (group 1 is what stands before the value) and the password of an address (group 2).
pub fn shapes() -> (&'static [Regex], &'static Regex, &'static Regex) {
    let (fixed, bearer, _, userinfo) = patterns();
    (fixed, bearer, userinfo)
}

/// Whether `value` holds a token of a known shape: a fixed pattern above (a prefix, a JWT, a Telegram token, a key block) or what the
/// memory guard's own rules find. Judged before any exemption, also inside brackets (`{{ASIA...}}`): a known prefix always wins.
pub fn known_secret(value: &str) -> bool {
    known_token(value) || kagent_core::secrets::find_secret(value).is_some()
}

/// Whether `text` holds a token of a fixed pattern above (the memory guard refuses these too).
pub fn known_token(text: &str) -> bool {
    patterns().0.iter().any(|re| re.is_match(text))
}

/// Fake tokens of each documented shape, made here for the tests: the prefix and a filler of the right length.
#[cfg(test)]
pub(crate) fn fakes() -> Vec<String> {
    let f = |n: usize| "Fk9".repeat(n).chars().take(n).collect::<String>();
    vec![
        format!("sk-proj-{}", f(24)),
        format!("{}_live_{}", "sk", f(24)),
        format!("{}_test_{}", "rk", f(24)),
        format!("ghp_{}", f(36)),
        format!("gho_{}", f(36)),
        format!("github_pat_{}", f(40)),
        format!("glpat-{}", f(20)),
        format!("glpat-{}", "Fkq".repeat(7)),
        format!("{}-{}-{}", concat!("xo", "xb"), "123456789012", f(24)),
        format!("{}-{}", concat!("xo", "xp"), f(30)),
        format!("xapp-1-{}", f(30)),
        format!("AKIA{}", "FAKE0123456789AB"),
        format!("ASIA{}", "FAKE0123456789AB"),
        format!("AIza{}", f(35)),
        format!("hf_{}", f(34)),
        format!("npm_{}", f(36)),
        format!("pypi-AgE{}", f(60)),
        format!("eyJ{}.{}.{}", f(12), f(20), f(16)),
        format!("123456789:{}", f(35)),
    ]
}

/// `text` with the secrets taken out. A value after a name that holds KEY, TOKEN, SECRET or PASSWORD goes only when it looks like
/// one (8 characters or more, with a letter in it, and no placeholder or description: `secret_shape`): a count of tokens stays a
/// count, `API_KEY={{API_KEY}}` stays as it is. Then a secret named in a sentence (`prose`).
pub fn secrets(text: &str) -> String {
    let (fixed, bearer, named, userinfo) = patterns();
    let mut out = text.to_string();
    for re in fixed {
        out = re.replace_all(&out, "<redacted: secret>").into_owned();
    }
    out = bearer.replace_all(&out, "${1}<redacted>").into_owned();
    out = userinfo.replace_all(&out, "${1}<redacted>@").into_owned();
    out = named
        .replace_all(&out, |c: &Captures| {
            let value = &c[4];
            // A quoted value is judged as before (no exempt shape): the memory guard never takes one out either.
            let exempt = if c[3].is_empty() { value.starts_with("<redacted") || secret_shape::not_a_secret(value) } else { value.starts_with('<') };
            // What the code check writes in place of a value it took out (security-checks.md section 16.2).
            let exempt = exempt || value == "[secret:";
            if value.chars().any(char::is_alphabetic) && !exempt {
                format!("{}{}{}<redacted>", &c[1], &c[2], &c[3])
            } else {
                c[0].to_string()
            }
        })
        .into_owned();
    // Last, a secret named in a sentence (import.md section 10.4.1): a value masked above is a placeholder and is left alone.
    prose::mask(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_tokens_and_named_values_are_taken_out_and_plain_text_is_not() {
        let text = "export ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789\n\
                    curl -H 'Authorization: Bearer abcdef123456.zzz' https://x\n\
                    ghp_0123456789abcdefghijklmnopqrstuvwxyzAB and AKIAABCDEFGHIJKLMNOP\n\
                    password: hunter2hunter2\n\
                    -----BEGIN RSA PRIVATE KEY-----\nMIIEvQIBADANBg\n-----END RSA PRIVATE KEY-----\n\
                    eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let out = secrets(text);
        for leaked in ["sk-ant-api03", "abcdef123456", "ghp_0123", "AKIAABCDEFGHIJ", "hunter2hunter2", "MIIEvQIBADANBg", "eyJhbGciOiJIUzI1NiJ9", "dBjftJeZ4CV"] {
            assert!(!out.contains(leaked), "{leaked} is still there: {out}");
        }
        assert!(out.contains("ANTHROPIC_API_KEY=<redacted: secret>") && out.contains("Authorization: Bearer <redacted>") && out.contains("password: <redacted>"));
        let url = secrets("db at postgres://dev:S3cretPass99@db.example:5432/x and https://example.com/a@b and ssh://git@host/r");
        assert_eq!(url, "db at postgres://dev:<redacted>@db.example:5432/x and https://example.com/a@b and ssh://git@host/r");
        let plain = "max_tokens: 100000, the key idea is simple, token_count = 12345678, see key: value";
        assert_eq!(secrets(plain), plain, "numbers and short words are left alone");
    }

    #[test]
    fn a_token_with_a_known_prefix_is_masked_without_a_name_before_it() {
        for (k, t) in fakes().iter().enumerate() {
            let line = format!("use {t} here");
            let out = secrets(&line);
            assert_eq!(out, "use <redacted: secret> here", "shape {k}");
        }
        // Inside an address, and a PGP block.
        let tg = format!("https://api.telegram.org/bot123456789:{}/sendMessage", "Fk9".repeat(12));
        assert!(!secrets(&tg).contains("Fk9Fk9"), "the Telegram token in an address");
        let pgp = "-----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYBFake0123\n-----END PGP PRIVATE KEY BLOCK-----\nafter";
        assert_eq!(secrets(pgp), "<redacted: secret>\nafter");
    }

    #[test]
    fn a_commit_id_a_uuid_and_a_sha256_are_not_masked() {
        for (k, line) in [
            "commit 1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b and short 1a2b3c4",
            "session 550e8400-e29b-41d4-a716-446655440000",
            "sha256: 63f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c7d9e1f2",
            "at 12:30:45, build 20261224:1, port 8080",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(secrets(line), *line, "case {k}");
        }
    }
}
