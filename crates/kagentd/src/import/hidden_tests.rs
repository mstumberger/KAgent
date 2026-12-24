//! Hidden characters cannot split a cue or a prefix (import.md section 10.4.1, S5 of the review): a copy without them is judged too.
//! Every token is a fake made in the test; a failure names the case, never the text.

use super::instructions_prep::{prepare, HIDDEN};
use crate::memory::find_secret;

const ZW: char = '\u{200b}';

fn prep(text: &str) -> Result<super::instructions_prep::Prepared, String> {
    prepare(text.as_bytes(), "Claude Code", "~/p/CLAUDE.md", chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(), None)
}

#[test]
fn a_hidden_character_inside_a_cue_or_a_prefix_refuses_the_file() {
    let ghp = format!("gh{ZW}p_{}", "Fk9".repeat(12));
    let glpat = format!("gl{ZW}pat-{}", "Fkq".repeat(7));
    for (k, text) in [format!("pass{ZW}word: Hunter22x"), format!("the pass{ZW}word is Hk9ab1x"), format!("use {ghp} here"), format!("use {glpat} here")].iter().enumerate() {
        let why = prep(text).expect_err("refused");
        assert!(why == HIDDEN || why.contains("hidden characters"), "case {k}: the reason names hidden characters");
        assert!(!why.contains("Hunter") && !why.contains("Hk9ab") && !why.contains("Fk9") && !why.contains("Fkq"), "case {k}: no content");
        assert!(find_secret(text).is_some(), "case {k}: the guard refuses it too");
    }
}

#[test]
fn a_hidden_character_inside_a_value_is_masked_with_it() {
    let p = prep(&format!("the password is Hun{ZW}ter22x\n")).expect("masked, not refused");
    assert_eq!(p.secrets, 1);
    assert!(!format!("{p:?}").contains("ter22x"), "nothing of the value is left");
}

#[test]
fn plain_text_with_hidden_characters_is_unaffected() {
    let text = format!("Hello{ZW} world.\nKeep\tthe tabs and a0123456789abcdef\t0123456789abcdef columns.\n");
    let p = prep(&text).expect("imported");
    assert_eq!((p.secrets, p.hidden), (0, 1));
    assert!(find_secret(&format!("Hello{ZW} world")).is_none());
    assert!(find_secret("a0123456789abcdef\t0123456789abcdef").is_none(), "a tab still separates words for the guard");
}

/// The import's own check: a `NAME=value` the guard never refused (`DB_PASSWORD=` has no word boundary before the name) is found in
/// the copy without hidden characters and refuses the file with the fixed reason.
#[test]
fn the_import_refuses_a_name_split_by_a_hidden_character_that_the_guard_does_not_know() {
    assert_eq!(prep(&format!("DB_PASS{ZW}WORD=postgresX9")).err().as_deref(), Some(HIDDEN));
}

/// The guard knows every fixed prefix of the import, not only its own: a bare `glpat-` token is refused.
#[test]
fn the_guard_refuses_a_token_with_a_prefix_of_the_import() {
    for (k, t) in super::redact::fakes().iter().enumerate() {
        assert!(find_secret(&format!("use {t} here")).is_some(), "token {k}");
    }
}
