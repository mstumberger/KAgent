//! The new rules only ADD masking and refusing (import.md section 10.4.1, "Only more"): for every input of the corpus, what the rules
//! of origin/master masked or refused is still masked or refused, unless the value is one of the exempt shapes the spec names
//! (a placeholder, `$VAR`/`${VAR}`, an environment variable name, a path or an address without a long mixed segment).
//!
//! `old_secrets` and `old_guard` are copies of `import::redact::secrets` and `memory::guard::find_secret` as they were on origin/master
//! (003cdb680), kept here only as the reference. Every token is a fake made in the test; a failure names the case index only.

use std::sync::OnceLock;

use regex::{Captures, Regex};

use super::redact::{fakes, secrets};
use crate::memory::find_secret;

fn old_patterns() -> &'static (Vec<Regex>, Regex, Regex, Regex) {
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
            Regex::new(r"(?i)\b([a-z][a-z0-9+.-]*://[^\s/:@]+:)([^\s@/]+)@").expect("a fixed pattern"),
        )
    })
}

/// origin/master's `import::redact::secrets`.
fn old_secrets(text: &str) -> String {
    let (fixed, bearer, named, userinfo) = old_patterns();
    let mut out = text.to_string();
    for re in fixed {
        out = re.replace_all(&out, "<redacted: secret>").into_owned();
    }
    out = bearer.replace_all(&out, "${1}<redacted>").into_owned();
    out = userinfo.replace_all(&out, "${1}<redacted>@").into_owned();
    named
        .replace_all(&out, |c: &Captures| {
            let value = &c[4];
            if value.chars().any(char::is_alphabetic) && !value.starts_with('<') {
                format!("{}{}{}<redacted>", &c[1], &c[2], &c[3])
            } else {
                c[0].to_string()
            }
        })
        .into_owned()
}

/// origin/master's `memory::guard::find_secret`.
fn old_guard(text: &str) -> bool {
    static P: OnceLock<Regex> = OnceLock::new();
    let re = P.get_or_init(|| Regex::new(r"<redacted(?::[^<>\n]*)?>").expect("a fixed pattern"));
    kagent_core::secrets::find_secret(&re.replace_all(text, "")).is_some()
}

/// `(line, value, exempt)`: the value is what a mask must take out; `exempt` marks the shapes the spec lets through.
fn corpus() -> Vec<(String, String, bool)> {
    let s = |l: &str, v: &str, e: bool| (l.to_string(), v.to_string(), e);
    let mut c = vec![
        // The inputs of the old tests (redact.rs, memory/guard.rs).
        s("export ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789", "abcdefghijklmnopqrstuvwxyz0123456789", false),
        s("curl -H 'Authorization: Bearer abcdef123456.zzz' https://x", "abcdef123456.zzz", false),
        s("password: hunter2hunter2", "hunter2hunter2", false),
        s("db at postgres://dev:S3cretPass99@db.example:5432/x", "S3cretPass99", false),
        s("max_tokens: 100000, the key idea is simple, token_count = 12345678, see key: value", "12345678", false),
        s("OpenAI key sk-abc123def456ghi789jkl012mno", "sk-abc123def456ghi789jkl012mno", false),
        s("AWS access key AKIAIOSFODNN7EXAMPLE", "AKIAIOSFODNN7EXAMPLE", false),
        s("wifi password: hunter2hunter2", "hunter2hunter2", false),
        s("router token: 0123456789abcdef0123", "0123456789abcdef0123", false),
        s("the disk id is a3f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c", "a3f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c", false),
        s("encoded: QmFzZTY0U3RyaW5nV2l0aExvbmdSdW5PZlNlY3JldA==", "QmFzZTY0U3RyaW5nV2l0aExvbmdSdW5PZlNlY3JldA==", false),
        s("Password = 0123456789abcdef0123", "0123456789abcdef0123", false),
        s("API_KEY=0123456789abcdef", "0123456789abcdef", false),
        s("token: abcdefgh123", "abcdefgh123", false),
        s("the printer is in the hallway", "hallway", false),
        s("Ask before changing anything; the token bucket of the API is small.", "small", false),
        // M2: plain and quoted words in the structured forms.
        s("DB_PASSWORD=postgres", "postgres", false),
        s("PASSWORD=Swordfishes", "Swordfishes", false),
        s("DB_PASSWORD=\"Swordfish\"", "Swordfish", false),
        s("password: postgresql", "postgresql", false),
        s("password: \"swordfish\"", "swordfish", false),
        s("let token = get_token();", "get_token();", false),
        s("token = process.env.API_TOKEN", "process.env.API_TOKEN", false),
        s("password: f(Hunter22!)", "f(Hunter22!)", false),
        // A quoted value is judged with its quotes: never one of the exempt shapes.
        s("API_KEY=\"${GH_TOKEN}\"", "${GH_TOKEN}", false),
        s("token: \"{{API_KEY}}\"", "{{API_KEY}}", false),
        // S1, S2: a call with a literal, a bracket with a secret inside, a filler with digits or symbols.
        s("PASSWORD=x[Kq9#pw77]", "Kq9#pw77", false),
        s("password: {Hunter22x}", "Hunter22x", false),
        s("password: [Hunter22x]", "Hunter22x", false),
        s("password: %Hunter22x%", "Hunter22x", false),
        s("token: $Hunter22x", "Hunter22x", false),
        s("password: changeme123", "changeme123", false),
        s("password: Example2024!", "Example2024", false),
        s("password: Dummy#pass9", "Dummy#pass9", false),
        s("PASSWORD=your-token-9x", "your-token-9x", false),
        s("secret: example-secret", "example-secret", true),
        s("token: {{TOKEN_1}}", "{{TOKEN_1}}", true),
        // M3: a webhook address is the secret.
        s(concat!("SLACK_WEBHOOK_TOKEN=https://hooks.slack.com/", "services/T00000000/", "B00000000/", "Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9"), "Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9", false),
        s(
            concat!("token: https://discord.com/api/", "webhooks/123456789012345678/", "Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9q"),
            "Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9Fk9q",
            false,
        ),
        // The exempt shapes the spec names.
        s("password: <your-password-here>", "<your-password-here>", true),
        s("token = {{API_KEY}}", "{{API_KEY}}", true),
        s("API_KEY=$OPENAI_API_KEY", "$OPENAI_API_KEY", true),
        s("token: ${GH_TOKEN}", "${GH_TOKEN}", true),
        s("password: ********", "********", true),
        s("password: changeme", "changeme", true),
        s("the password is xxxxxxxx", "xxxxxxxx", true),
        s("token: ~/.config/kagent-test/token.txt", "~/.config/kagent-test/token.txt", true),
        s("password = /run/secrets/db_password", "/run/secrets/db_password", true),
        s("api key: OPENAI_API_KEY", "OPENAI_API_KEY", true),
        s("token: https://github.com/settings/tokens", "https://github.com/settings/tokens", true),
    ];
    // M1: every known prefix in every placeholder shape.
    for t in fakes() {
        for w in [format!("{{{{{t}}}}}"), format!("${{{t}}}"), format!("<{t}>"), format!("[{t}]"), format!("{{{t}}}"), t.clone()] {
            c.push((format!("token: {w}"), t.clone(), false));
        }
    }
    c
}

#[test]
fn what_origin_master_masked_or_refused_is_still_masked_or_refused() {
    let corpus = corpus();
    assert!(corpus.len() >= 100, "the corpus has {} inputs", corpus.len());
    for (k, (line, value, exempt)) in corpus.iter().enumerate() {
        let (masked, refused) = (!secrets(line).contains(value.as_str()), find_secret(line).is_some());
        if *exempt {
            assert!(!masked && !refused, "case {k}: an exempt shape is neither masked nor refused");
            continue;
        }
        if !old_secrets(line).contains(value.as_str()) {
            assert!(masked, "case {k}: origin/master masked it, so does the branch");
        }
        if old_guard(line) {
            assert!(refused, "case {k}: origin/master refused it, so does the branch");
        }
    }
}
