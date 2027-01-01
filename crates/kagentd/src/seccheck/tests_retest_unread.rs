//! A retest that could not look says `not_checked` (security-checks.md section 20.3): a missing or replaced file, a folder the login
//! cannot search and a site that answers every path alike. A retest touches its own finding only, and keeps its snapshot.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::checks::{Outcome, PUBLIC_FILES};
use super::findings::Finding;
use super::test_rig::{rig, DAY};
use super::tests_code::token;
use super::tests_code_runs::{git, planted};
use super::tests_retest::{leaked, only, retest, snapshots};
use super::tests_runs::run;
use super::tests_server_rig::{proven, ran, server_play};
use super::tests_site_rig::{ports, reply};
use super::tests_site_runs::lab;

fn said(r: &super::retest::Retest) -> (&str, &str) {
    (r.result.as_str(), r.reason.as_str())
}

const UNREAD: (&str, &str) = ("not_checked", "the check did not read the place this time");

#[tokio::test]
async fn a_missing_or_replaced_file_is_not_checked_and_a_removed_one_is_gone() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    std::fs::remove_file(dir.join("config.py")).unwrap();
    assert_eq!((said(&retest(&r.sec, &f.id).await), only(&r).state.as_str()), (UNREAD, "open"));
    std::os::unix::fs::symlink("/dev/null", dir.join("config.py")).unwrap();
    assert_eq!((said(&retest(&r.sec, &f.id).await), only(&r).state.as_str()), (UNREAD, "open"));
    std::fs::remove_file(dir.join("config.py")).unwrap();
    git(&dir, "rm", &["-q", "-f", "--cached", "--", "config.py"]);
    assert_eq!(retest(&r.sec, &f.id).await.result, "gone");
    assert_eq!(only(&r).state, "fixed");
}

#[tokio::test]
async fn a_folder_the_login_cannot_search_is_not_checked() {
    let line = "644 www 10 /var/www/shop/.env";
    let (r, fake, t) = proven(&[("envs", 0, line)]).await;
    let token = r.sec.store.proof(&t).unwrap().token;
    assert_eq!(ran(&r, &t, "server-files").await, Outcome::Ran);
    let f = only(&r);
    fake.plays(&server_play(&token, &[("envs", 65, "")]));
    assert_eq!((said(&retest(&r.sec, &f.id).await), only(&r).state.as_str()), (UNREAD, "open"));
    fake.plays(&server_play(&token, &[("envs", 0, "")]));
    assert_eq!(retest(&r.sec, &f.id).await.result, "gone");
    assert_eq!(only(&r).state, "fixed");
}

#[tokio::test]
async fn a_site_that_answers_every_path_alike_is_not_checked() {
    let _ports = ports().await;
    let (alike, removed) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (a, b) = (alike.clone(), removed.clone());
    let lab = lab(Arc::new(move |g| {
        if a.load(Ordering::SeqCst) || (g.path == "/.env" && !b.load(Ordering::SeqCst)) {
            return reply(200, &[], b"DB_HOST=1\n");
        }
        reply(404, &[], b"")
    }))
    .await;
    let target = lab.proven().await;
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    let env = || {
        let all: Vec<Finding> = lab.sec.store.findings(Some(&target.id), None, lab.sec.now()).unwrap();
        all.into_iter().find(|f| f.place.ends_with("/.env")).unwrap()
    };
    let id = env().id;
    alike.store(true, Ordering::SeqCst);
    assert_eq!((said(&retest(&lab.sec, &id).await), env().state.as_str()), (UNREAD, "open"));
    alike.store(false, Ordering::SeqCst);
    removed.store(true, Ordering::SeqCst);
    assert_eq!(retest(&lab.sec, &id).await.result, "gone");
    assert_eq!(env().state, "fixed");
}

#[tokio::test]
async fn a_retest_of_one_finding_leaves_the_other_of_the_check() {
    let r = rig();
    let second = format!("DB_PASSWORD = \"{}\"\n", super::tests_code::password());
    let t = planted(&r, "work", &[("a.py", &format!("GITHUB = \"{}\"\n", token())), ("b.py", &second)]);
    assert_eq!(run(&r, &t.id, "secrets").await.unwrap(), Outcome::Ran);
    let at = |place: &str| r.sec.store.findings(None, None, r.sec.now()).unwrap().into_iter().find(|f| f.place.starts_with(place)).unwrap();
    let (a, b) = (at("a.py"), at("b.py"));
    super::tests_code_runs::put(&r.home.join("work"), "a.py", "GITHUB = None\n");
    assert_eq!(retest(&r.sec, &a.id).await.result, "gone");
    let after = at("b.py");
    assert_eq!((after.state, after.retests_total, snapshots(&at("b.py")), after.evidence), (b.state, 0, 0, b.evidence));
}

#[tokio::test]
async fn a_retest_long_after_the_fix_keeps_its_snapshot() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    super::tests_code_runs::put(&dir, "config.py", "GITHUB = None\n");
    assert_eq!(retest(&r.sec, &f.id).await.result, "gone");
    r.pass(91 * DAY);
    // The proof of the folder has lapsed by then.
    r.sec.verify(&f.target, "owner").await.unwrap();
    assert_eq!(retest(&r.sec, &f.id).await.result, "gone");
    let after = only(&r);
    assert_eq!((after.retests_total, snapshots(&after)), (2, 2), "a snapshot stays as long as its record");
    for piece in &after.evidence {
        r.sec.store.evidence(&after.id, &piece.sha256).unwrap();
    }
}
