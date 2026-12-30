//! What a finding of a leaked secret may show (security-checks.md section 16.2, T-09): the place, the name before the value and the
//! marker. No part of six characters of a value is anywhere (`nowhere`). Every secret is put together at run time.

use super::checks::Outcome;
use super::code_findings::fingerprint;
use super::settings::Target;
use super::test_rig::{rig, Rig};
use super::tests_code::{password, token};
use super::tests_code_runs::{direct, holds_a_part, nowhere, planted};
use super::tests_runs::run;

/// Runs `secrets` and gives the findings as `(place, evidence)`.
async fn seen(r: &Rig, t: &Target) -> Vec<(String, String)> {
    assert_eq!(run(r, &t.id, "secrets").await.unwrap(), Outcome::Ran);
    let all = r.sec.store.findings(Some(&t.id), None, r.sec.now()).unwrap();
    all.iter().map(|f| (f.place.clone(), r.sec.store.evidence(&f.id, &f.evidence[0].sha256).unwrap().1)).collect()
}

fn print_of(r: &Rig, value: &str) -> String {
    fingerprint(&r.sec.code_env().key.unwrap(), value)
}

#[tokio::test]
async fn url_password_with_at_sign() {
    let r = rig();
    let value = ["p@ss", "w0rd", "Long9@", "Q7xT"].concat();
    let t = planted(&r, "work", &[("db.txt", &format!("db: postgres://app:{value}@db.local/x\n"))]);
    let found = seen(&r, &t).await;
    assert_eq!(found, [(format!("db.txt:1 [URL password #{}]", print_of(&r, &value)), "db.txt:1\n[secret: URL password]".to_string())]);
    nowhere(&r, &t.id, &[value], &[]).await;
}

#[tokio::test]
async fn quoted_value_with_escaped_quote() {
    let r = rig();
    let value = ["Ab9!xK2m", "Qe5&Rt8z", "\\\"", "Hy6*Lp1c", "Vd4%"].concat();
    let t = planted(&r, "work", &[("a.py", &format!("DB_PASSWORD = \"{value}\"\n"))]);
    let found = seen(&r, &t).await;
    assert_eq!(found, [(format!("a.py:1 [named value #{}]", print_of(&r, &value)), "a.py:1\nDB_PASSWORD = [secret: named value]".to_string())]);
    nowhere(&r, &t.id, &[value], &[]).await;
}

#[tokio::test]
async fn neighbour_secret_cut_from_its_name() {
    let r = rig();
    // Too short for a named value, so it is not detected; the old cut of 60 characters fell between its name and it.
    let near = ["Xk4v", "Q8mZ", "2wLt"].concat();
    let t = planted(&r, "work", &[("a.py", &format!("db_password=\"{near}\"{}key = \"{}\" # {near}\n", ",".repeat(40), token()))]);
    let found = seen(&r, &t).await;
    assert_eq!(found.len(), 1);
    assert!(!holds_a_part(found[0].1.as_bytes(), std::slice::from_ref(&near)), "a neighbour of the found value is in the evidence");
    assert_eq!(found[0].1, "a.py:1\nkey = [secret: GitHub token]");
    nowhere(&r, &t.id, &[near, token()], &[]).await;
}

#[tokio::test]
async fn a_user_name_or_a_long_name_is_not_shown() {
    let r = rig();
    // The user of an address can be the token itself; a name over 64 characters is left out whole, never cut.
    let user = ["Zq8n", "Wd3k", "Vb6t"].concat();
    let long = "Yt5r".repeat(20);
    let t = planted(&r, "work", &[("a.txt", &format!("https://{user}:{}@git.local/x\n{long} = \"{}\"\n", "Hs7w2Lm9", token()))]);
    let found = seen(&r, &t).await;
    assert_eq!(found.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["a.txt:1\n[secret: URL password]", "a.txt:2\n[secret: GitHub token]"]);
    nowhere(&r, &t.id, &[user, long, token()], &[]).await;
}

#[tokio::test]
async fn prefix_values_in_a_path() {
    let r = rig();
    let (short, tail, tiny) = (["Qw7!", "mZ9p", "L4vR", "8x2K"].concat(), "Tj5Yt8Ge", ["u9", "Kx2"].concat());
    let long = format!("{short}{tail}");
    let text = format!("A_SECRET = \"{short}\"\nB_SECRET = \"{long}\"\nx://me:{tiny}@h\n");
    let t = planted(&r, "work", &[(&format!("a/{long}/one.py"), &text), (&format!("b/x{tiny}y/two.py"), &text)]);
    let found = seen(&r, &t).await;
    assert_eq!(found.len(), 6);
    assert!(found.iter().all(|f| f.0.starts_with("a/[secret]/one.py:") || f.0.starts_with("b/[secret]/two.py:")), "a value is replaced whole, a short one with its folder");
    let mut held: Vec<String> = found.into_iter().flat_map(|f| [f.0, f.1]).collect();
    held.extend(r.sec.store.assets(Some(&t.id)).unwrap().into_iter().map(|a| a.value));
    assert!(held.iter().all(|h| !h.contains(&tiny) && !h.contains(tail)), "a value or its tail is in a name");
    nowhere(&r, &t.id, &[long], &[]).await;
}

#[tokio::test]
async fn a_very_short_or_example_password_does_not_hide_every_path() {
    let r = rig();
    let text = "x://me:p@h\nx://me:test@h\n";
    let t = planted(&r, "work", &[("tests/app.py", text), ("test/p/z.py", text)]);
    let found = seen(&r, &t).await;
    let places: std::collections::BTreeSet<&str> = found.iter().map(|f| f.0.split(':').next().unwrap()).collect();
    assert_eq!(places.into_iter().collect::<Vec<_>>(), ["[secret]/[secret]/z.py", "tests/app.py"]);
}

#[tokio::test]
async fn evidence_has_no_control_characters() {
    let r = rig();
    let name = "a\nb\u{1b}[31m\u{202e}c";
    // A hidden character inside a value: cleaning the name must not put the value together again.
    let broken = format!("{}\u{200b}{}.py", &password()[..9], &password()[9..]).replace('/', "");
    let text = format!("PASSWORD = \"{}\"\n", password());
    let t = planted(&r, "work", &[(&format!("{name}.py"), &text), (&format!("{name}.pem"), "x\n"), (&broken, &text)]);
    for (check, breaks, count) in [("secrets", 1, 2), ("files", 0, 1)] {
        let report = direct(&r, &t, check, |_| {}).await;
        let pieces: Vec<&str> = report.found.iter().filter(|f| f.severity != "low").map(|f| f.evidence.as_str()).collect();
        assert_eq!(pieces.len(), count, "{check}");
        for text in pieces {
            assert_eq!(text.chars().filter(|c| *c == '\n').count(), breaks, "{check}: {text:?}");
            assert!(!text.chars().any(|c| (c.is_control() && c != '\n') || ('\u{202a}'..='\u{202e}').contains(&c)), "{check}: {text:?}");
        }
    }
    run(&r, &t.id, "secrets").await.unwrap();
    nowhere(&r, &t.id, &[password()], &[]).await;
}
