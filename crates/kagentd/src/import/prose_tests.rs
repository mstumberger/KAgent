//! Secrets named in a sentence and placeholders (import.md section 10.4.1). Every secret here is an obviously fake string made in the
//! test; a failure message names the case, never the text, so no secret-like value is printed.

use std::time::{Duration, Instant};

use super::prose::{mask, MASK};
use super::redact::secrets;
use crate::memory::find_secret;

/// A fake value of a secret's shape: letters with digits in it, 8 characters or more.
fn fake(n: u32) -> String {
    format!("FaKe{n}p9x")
}

/// No run of 3 characters of `value` is in `out` (the mask keeps nothing of it).
fn nothing_of(value: &str, out: &str) -> bool {
    let v: Vec<char> = value.chars().collect();
    v.windows(3).all(|w| !out.contains(&w.iter().collect::<String>()))
}

#[test]
fn each_cue_with_each_connector_masks_the_value_and_keeps_the_cue() {
    let cues = ["password", "Password", "passwd", "pwd", "passphrase", "secret", "token", "api key", "apikey", "api-key", "API_KEY", "access key", "secret key", "private key", "credentials", "credential"];
    let connectors = [":", " :", " =", "=", " ->", " =>", " :=", " is", " was", " are", " is:"];
    for (i, cue) in cues.iter().enumerate() {
        for (j, conn) in connectors.iter().enumerate() {
            let v = fake((i * 100 + j) as u32);
            let line = format!("so the {cue}{conn} {v} here");
            let out = secrets(&line);
            assert_eq!(out, format!("so the {cue}{conn} {MASK} here"), "cue {i} connector {j}");
            assert!(nothing_of(&v, &out) && find_secret(&out).is_none(), "cue {i} connector {j}: masked and clean");
            assert!(find_secret(&line).is_some(), "cue {i} connector {j}: the guard refuses the unmasked line");
        }
    }
}

#[test]
fn words_between_the_cue_and_the_connector_markup_and_bearer() {
    let v = fake(1);
    for (k, (line, want)) in [
        (format!("The password of the NAS is {v}."), format!("The password of the NAS is {MASK}.")),
        (format!("my wifi password for guests is: {v}"), format!("my wifi password for guests is: {MASK}")),
        (format!("**Password**: {v}"), format!("**Password**: {MASK}")),
        (format!("{{\"token\": \"{v}\"}}"), format!("{{\"token\": \"{MASK}\"}}")),
        (format!("use bearer {v} for it"), format!("use bearer {MASK} for it")),
        (format!("Bearer token: {v}"), format!("Bearer token: {MASK}")),
        ("the pin is 4821".to_string(), format!("the pin is {MASK}")),
        ("PIN: 004821".to_string(), format!("PIN: {MASK}")),
        ("the password is 123456".to_string(), format!("the password is {MASK}")),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(secrets(&line), want, "case {k}");
    }
    // Too far: five words between the cue and the connector.
    let far = format!("the password we keep for the old NAS is {v}");
    assert_eq!(secrets(&far), far);
}

#[test]
fn slovenian_cues() {
    let v = fake(2);
    for (k, cue) in ["geslo", "Geslo", "gesla", "geslu", "geslom", "gesli", "žeton", "Žetona", "žetonu", "zeton", "ključ", "ključa", "ključem", "kljuc"].iter().enumerate() {
        for conn in [" je", ":", " ="] {
            let line = format!("{cue}{conn} {v}");
            assert_eq!(secrets(&line), format!("{cue}{conn} {MASK}"), "case {k}");
        }
    }
    assert_eq!(secrets(&format!("Geslo za wifi je {v}")), format!("Geslo za wifi je {MASK}"));
    assert_eq!(secrets(&format!("ključ API je {v}")), format!("ključ API je {MASK}"));
    // An ordinary Slovenian sentence stays.
    for plain in ["geslo je shranjeno v upravitelju", "ključ je v predalu", "žeton velja eno uro"] {
        assert_eq!(secrets(plain), plain);
        assert!(find_secret(plain).is_none(), "{plain}");
    }
}

#[test]
fn placeholders_are_not_masked_and_not_refused() {
    for (k, line) in [
        "password: <your-password-here>",
        "token = {{API_KEY}}",
        "API_KEY={{API_KEY}}",
        "API_KEY=$OPENAI_API_KEY",
        "export GITHUB_TOKEN=${GH_TOKEN}",
        "token: ${GH_TOKEN}",
        "the password is xxxxxxxx",
        "password: ********",
        "password = ...",
        "password: changeme",
        "secret: example-secret",
        "the api key is your-api-key-here",
        "token: <token>",
        "\"password\": \"<your password>\"",
        "the token is `[TOKEN]`",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(secrets(line), *line, "case {k}: not masked");
        assert!(find_secret(line).is_none(), "case {k}: not refused");
    }
}

#[test]
fn a_path_an_environment_variable_name_and_code_are_not_masked() {
    for (k, line) in [
        "the token is in ~/.config/gh/hosts.yml",
        "the token is stored in GH_TOKEN",
        "token: ~/.config/kagent-test/token.txt",
        "password = /run/secrets/db_password",
        "api key: OPENAI_API_KEY",
        "the token is `GH_TOKEN`",
        "token: https://github.com/settings/tokens",
        "the token is get_token()",
        "the token is process.env.API_TOKEN",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(secrets(line), *line, "case {k}: not masked");
        assert!(find_secret(line).is_none(), "case {k}: not refused");
    }
}

#[test]
fn an_ordinary_sentence_with_a_cue_word_is_left_alone() {
    for (k, line) in [
        "the password is rotated monthly",
        "The API key is required for the deploy.",
        "the API key is OpenAI's, never ours",
        "Ask before changing anything; the token bucket of the API is small.",
        "Tokens: 4096 per request, max tokens: 100000",
        "the secret is out",
        "pin the version to 1.2.3",
        "pin: 12",
        "Use a bearer token from the keyring.",
        "the token expires in 3600 seconds",
        "the password must be at least 12 characters",
        "the token was 2026-12-24 old",
        "password: hunt2",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(secrets(line), *line, "case {k}: not masked");
        assert!(find_secret(line).is_none(), "case {k}: not refused");
    }
}

#[test]
fn two_secrets_on_one_line_and_quoted_values() {
    let (a, b) = (fake(3), fake(4));
    let out = secrets(&format!("password: {a} and the token is {b}."));
    assert_eq!(out, format!("password: {MASK} and the token is {MASK}."));
    assert!(nothing_of(&a, &out) && nothing_of(&b, &out));
    for (k, (line, want)) in [
        (format!("the token is `{a}`"), format!("the token is `{MASK}`")),
        (format!("passphrase is 'correct horse {a}'"), format!("passphrase is '{MASK}'")),
        ("password: \"swordfish\"".to_string(), format!("password: \"{MASK}\"")),
        (format!("\"api_key\": \"{a}\","), format!("\"api_key\": \"{MASK}\",")),
    ]
    .into_iter()
    .enumerate()
    {
        let out = secrets(&line);
        assert_eq!(out, want, "case {k}");
        assert!(nothing_of(&a, &out), "case {k}: nothing of the value");
    }
}

#[test]
fn a_masked_value_is_not_masked_again_and_the_count_is_right() {
    // The `NAME: value` rule masks first; the sentence rule leaves its placeholder alone.
    let line = format!("password: {}{}", fake(5), fake(6));
    assert_eq!(secrets(&line), format!("password: {MASK}"));
    assert_eq!(mask("password: <redacted> and token: <redacted: secret>"), "password: <redacted> and token: <redacted: secret>");
    let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    let text = format!("# Notes\nThe password of the NAS is {}.\ngeslo je {}\nthe token is stored in GH_TOKEN\n", fake(7), fake(8));
    let p = super::instructions_prep::prepare(text.as_bytes(), "Claude Code", "~/p/CLAUDE.md", date, None).expect("masked, not refused");
    assert_eq!(p.secrets, 2);
    let debug = format!("{p:?}");
    assert!(nothing_of(&fake(7), &debug) && nothing_of(&fake(8), &debug), "the Debug of the prepared file holds nothing of a value");
    assert!(p.preview.iter().any(|l| l == &format!("The password of the NAS is {MASK}.")));
}

#[test]
fn a_refusal_holds_nothing_of_a_value() {
    let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    // A long hex run is left after masking: the file is refused, and the reason names only the kind.
    let text = format!("the password is {}\nid 63f9c2e1b4d6f807162534475869a1b3c5d7e9f0a2b4c6d8e0f1a3b5c7d9e\n", fake(9));
    let why = super::instructions_prep::prepare(text.as_bytes(), "Claude Code", "~/p/CLAUDE.md", date, None).expect_err("refused");
    assert!(why.contains("looks like a secret") && nothing_of(&fake(9), &why), "the reason holds nothing of the value");
    // The guard's own answer is a fixed kind.
    assert_eq!(find_secret(&format!("the password is {}", fake(9))), Some(crate::memory::SECRET_IN_PROSE));
}

#[test]
fn a_hostile_input_is_scanned_in_bounded_time_without_a_panic() {
    // 5 MB of one line, of nothing but cue words, of cues with an endless value; 1 MB of letters outside ASCII. The bound is generous
    // for a debug build: the work is linear, a regex that backtracked or a quadratic scan would take hours here.
    let (mb, one) = (5 * 1024 * 1024, 1024 * 1024);
    let inputs = [
        "a".repeat(mb),
        "password ".repeat(mb / 9),
        "token is ".repeat(mb / 9),
        format!("password: {}", "x1".repeat(mb / 2)),
        format!("password: \"{}", "y2".repeat(mb / 2)),
        "password: password: ".repeat(mb / 20),
        "geslo žeton ključ İs ".repeat(one / 30),
        format!("{}token", "ž".repeat(one / 2)),
    ];
    for (k, text) in inputs.iter().enumerate() {
        let start = Instant::now();
        let out = secrets(text);
        let _ = find_secret(&out);
        let _ = find_secret(text);
        assert!(start.elapsed() < Duration::from_secs(90), "input {k} took {:?}", start.elapsed());
    }
}
