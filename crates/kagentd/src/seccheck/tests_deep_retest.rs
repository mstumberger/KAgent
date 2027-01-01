//! What becomes of a review finding (security-checks.md section 21.5, rule A8): never fixed by absence, closed by a retest, its claim kept
//! apart.

use std::sync::atomic::Ordering::SeqCst;

use super::checks::Outcome;
use super::test_deep_rig::*;
use super::tests_code_runs::{planted, put};

const APP: &str = "import db\n\ndef order(id):\n    return db.get(id)\n";

#[tokio::test]
async fn a_second_audit_that_sees_nothing_fixes_nothing() {
    let turn = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let sees = turn.clone();
    let a = audit(move |r, _| match (second(r), first_area(r) && sees.load(SeqCst)) {
        (true, _) => text(KEEP),
        (_, true) => text(&reported("app.py", 3, 4, "missing-owner-check", "Anyone can read it")),
        _ => text(NONE),
    });
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    a.ran(&t).await;
    turn.store(false, SeqCst);
    a.r.pass(60);
    assert_eq!(a.ran(&t).await.0, Outcome::Ran);
    let f = &a.found(&t)[0];
    assert!(f.state == "open" && f.last_seen < a.r.sec.now(), "{f:?}");
}

#[tokio::test]
async fn a_retest_asks_no_model_and_follows_the_lines() {
    let a = audit(|r, _| match (second(r), first_area(r)) {
        (true, _) => text(KEEP),
        (_, true) => text(&reported("app.py", 3, 4, "missing-owner-check", "Anyone can read it")),
        _ => text(NONE),
    });
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    a.ran(&t).await;
    let (asked, id, dir) = (a.requests(), a.found(&t)[0].id.clone(), std::path::PathBuf::from(&t.value));
    // A retest needs no model.
    a.chat_model("");
    a.providers.update("here", |p| p.enabled = false).unwrap();
    let again = || async {
        a.r.pass(1);
        a.r.sec.retest(&id, "owner").await.unwrap().done.await.unwrap();
        let f = a.found(&t).remove(0);
        (f.retests[0].result.clone(), f.state, f.place)
    };
    let is = |r: &str, s: &str, p: &str| (r.to_string(), s.to_string(), p.to_string());
    assert_eq!(again().await, is("still_there", "open", "app.py:3-4"));
    put(&dir, "app.py", &format!("# moved\n{APP}"));
    assert_eq!(again().await, is("still_there", "open", "app.py:4-5"));
    std::fs::write(dir.join("app.py"), b"a\0b").unwrap();
    assert_eq!(again().await, is("not_checked", "open", "app.py:4-5"));
    put(&dir, "app.py", &APP.replace("db.get(id)", "db.get_of(user, id)"));
    assert_eq!(again().await, is("gone", "fixed", "app.py:4-5"));
    put(&dir, "app.py", APP);
    assert_eq!(again().await, is("still_there", "open", "app.py:3-4"));
    super::tests_code_runs::git(&dir, "rm", &["--cached", "-q", "--", "app.py"]);
    assert_eq!(again().await.0, "gone");
    assert_eq!(a.requests(), asked);
    assert!(a.found(&t)[0].claim.is_some());
    // The page's last audit is the audit, not a retest.
    assert_eq!(a.r.sec.deep_view(&t).unwrap()["last"]["checks"][0]["check"], "deep-audit");
    a.r.sec.remove_target(&t.id).unwrap();
    let left: i64 = a.r.sec.store.conn().query_row("SELECT count(*) FROM reviews", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn the_claim_is_on_the_page_and_in_an_export_and_not_in_the_tool_report_or_a_ticket() {
    let a = audit(|r, _| match (second(r), first_area(r)) {
        (true, _) => text(KEEP),
        (_, true) => text(&reported("app.py", 3, 4, "missing-owner-check", "Peculiar words of a model")),
        _ => text(NONE),
    });
    let t = planted(&a.r, "work", &[("app.py", APP)]);
    a.ran(&t).await;
    let f = a.found(&t).remove(0);
    for format in ["md", "json", "csv"] {
        let out = a.r.sec.export(&super::export::Of::Finding(f.id.clone()), format, "owner").unwrap();
        assert!(String::from_utf8(out.bytes).unwrap().contains("Peculiar words"), "{format}");
    }
    let report = a.r.sec.report_text(None, |_| true).unwrap();
    assert!(report.contains("app.py:3-4") && !report.contains("Peculiar"), "{report}");
    let ticket = super::ticket::description(&f, "work");
    assert!(ticket.contains("Deep audit") && !ticket.contains("Peculiar"), "{ticket}");
}
