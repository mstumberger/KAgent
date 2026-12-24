//! Secrets in imported text (import.md section 3): the keys and tokens that are in a transcript because a command printed them or
//! the owner pasted them. They are replaced before anything is stored. The daemon's own token goes through its redactor as well.

use std::sync::OnceLock;

use regex::{Captures, Regex};

use super::{prose, secret_shape};

fn patterns() -> &'static (Vec<Regex>, Regex, Regex, Regex) {
    static P: OnceLock<(Vec<Regex>, Regex, Regex, Regex)> = OnceLock::new();
    P.get_or_init(|| {
        let fixed = [
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)",
            r"\b(?:sk-[A-Za-z0-9_\-]{20,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|xox[abprs]-[A-Za-z0-9\-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_\-]{35}|glpat-[A-Za-z0-9_\-]{20,})",
            r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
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
            if value.chars().any(char::is_alphabetic) && !value.starts_with("<redacted") && !secret_shape::not_a_secret(value) {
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
}
