//! The exemptions of `secret_shape` never let through what the old rules masked or refused (import.md section 10.4.1, the security
//! review of the branch: M1 to M3, S1, S2). Every token is a fake made in the test; a failure names the case, never the text.

use super::redact::{fakes, secrets};
use crate::memory::find_secret;

/// M1: a known prefix wins over every placeholder shape, in the import and in the memory guard.
#[test]
fn a_known_prefix_always_wins_over_an_exemption() {
    for (k, t) in fakes().iter().enumerate() {
        for (w, wrapped) in [format!("{{{{{t}}}}}"), format!("${{{t}}}"), format!("<{t}>"), format!("[{t}]"), format!("{{{t}}}"), t.clone()].iter().enumerate() {
            let line = format!("token: {wrapped}");
            assert!(find_secret(&line).is_some(), "token {k} wrapper {w}: the guard refuses it");
            assert!(!secrets(&line).contains(t.as_str()), "token {k} wrapper {w}: the import masks it");
            assert!(!super::secret_shape::not_a_secret(wrapped), "token {k} wrapper {w}: no exemption");
        }
    }
}

/// M2: a plain or quoted word after `NAME=` or `name:` is a value, as on origin/master; only a sentence makes it a description.
#[test]
fn a_plain_or_quoted_word_after_a_name_stays_masked_and_refused() {
    // `refused`: the guard of origin/master refused it too (its marker needs a word boundary, so `DB_PASSWORD=` was only masked).
    for (k, (line, value, refused)) in [
        ("DB_PASSWORD=postgres", "postgres", false),
        ("PASSWORD=Swordfishes", "Swordfishes", true),
        ("DB_PASSWORD=\"Swordfish\"", "Swordfish", false),
        ("password: postgresql", "postgresql", true),
        ("password: \"swordfish\"", "swordfish", true),
        ("let token = get_token();", "get_token", true),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(!secrets(line).contains(value), "case {k}: masked");
        assert!(!refused || find_secret(line).is_some(), "case {k}: refused");
    }
    // In a sentence a plain word is a word.
    assert_eq!(secrets("the password is rotated monthly"), "the password is rotated monthly");
}

/// M3: a webhook address after a name is the secret; an address without a token in it is not.
#[test]
fn a_webhook_address_after_a_name_is_masked_and_refused() {
    let tail = "Fk9".repeat(8);
    for (k, line) in [
        format!("SLACK_WEBHOOK_TOKEN=https://hooks.slack.com/services/T00000000/B00000000/{tail}"),
        format!("token: https://discord.com/api/webhooks/123456789012345678/{tail}{tail}"),
        format!("the token is https://hooks.slack.com/services/T00000000/B00000000/{tail}"),
    ]
    .iter()
    .enumerate()
    {
        assert!(!secrets(line).contains(&tail), "case {k}: masked");
        assert!(find_secret(line).is_some(), "case {k}: refused");
    }
    let plain = "token: https://github.com/settings/tokens";
    assert!(secrets(plain) == plain && find_secret(plain).is_none());
}

/// S1, S2: a call with a literal inside, a bracket with a secret inside, a filler with digits or symbols: judged as values.
#[test]
fn code_brackets_and_fillers_do_not_hide_a_value() {
    for (k, v) in ["f(Hunter22!)", "x[Kq9#pw77]", "{Hunter22x}", "[Hunter22x]", "%Hunter22x%", "changeme123", "Example2024!", "Dummy#pass9"].iter().enumerate() {
        for (f, line) in [format!("password: {v}"), format!("PASSWORD={v}"), format!("the password is {v}")].iter().enumerate() {
            assert!(!secrets(line).contains(v), "value {k} form {f}: masked");
        }
        assert!(find_secret(&format!("password: {v}")).is_some(), "value {k}: refused");
        assert!(find_secret(&format!("the password is {v}")).is_some(), "value {k}: refused in a sentence");
    }
    // A call that only names its source stays a description in a sentence.
    for (k, line) in ["the token is std::env::var(\"GH_TOKEN\")", "the token is os.environ['TOKEN']", "the token is get_token()."].iter().enumerate() {
        assert_eq!(secrets(line), *line, "case {k}");
    }
}

/// S3: a cue inside a value that is no secret is judged on its own; S4: closing marks of the value are masked with it.
#[test]
fn the_next_cue_is_judged_and_no_tail_of_a_value_is_left() {
    assert_eq!(secrets("password: token: Xk9ab1"), "password: token: <redacted>");
    assert_eq!(secrets("the password is Hunter22!?"), "the password is <redacted>");
    assert_eq!(secrets("the password is Hunter22x."), "the password is <redacted>.");
    assert_eq!(secrets("the password is 'Hunter22x'!"), "the password is '<redacted>'!");
    let address = "token: https://example.com/a?password=Hk9ab1x";
    assert!(!secrets(address).contains("Hk9ab1x"), "a cue inside an exempt address");
    // A word longer than the cap is masked whole.
    let long = format!("the password is {} here", "Fk9".repeat(100));
    assert_eq!(secrets(&long), "the password is <redacted> here");
    let long_path = format!("the token is /{} here", "ab/".repeat(100));
    assert_eq!(secrets(&long_path), "the token is <redacted> here");
}
