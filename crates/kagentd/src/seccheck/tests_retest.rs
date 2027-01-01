//! A retest of one finding (security-checks.md section 20.3, rules E1 and E3): gone, still there, not checked, the records kept, and what
//! a retest never does.

use std::sync::Arc;

use super::checks::{Outcome, Report};
use super::findings::Finding;
use super::retest::{Retest, KEPT, ROLE_VERIFICATION};
use super::test_rig::{deps, rig, Rig};
use super::tests_code::token;
use super::tests_code_runs::{planted, put, NoSandbox};
use super::tests_runs::run;
use super::SecCheck;

/// A repository with one leaked key, found.
pub async fn leaked(r: &Rig) -> (std::path::PathBuf, Finding) {
    let t = planted(r, "work", &[("config.py", &format!("GITHUB = \"{}\"\n", token()))]);
    assert_eq!(run(r, &t.id, "secrets").await.unwrap(), Outcome::Ran);
    (r.home.join("work"), only(r))
}

pub fn only(r: &Rig) -> Finding {
    let all = r.sec.store.findings(None, None, r.sec.now()).unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.into_iter().next().unwrap()
}

pub async fn retest(sec: &Arc<SecCheck>, finding: &str) -> Retest {
    let started = sec.retest(finding, "owner").await.unwrap();
    let id = started.run_id.clone();
    started.done.await.unwrap();
    let all = sec.store.findings(None, None, sec.now()).unwrap();
    let latest = all.iter().find(|f| f.id == finding).unwrap().retests.first().unwrap().clone();
    assert_eq!(latest.run, id, "the record is there as soon as the run has ended");
    latest
}

pub fn snapshots(f: &Finding) -> usize {
    f.evidence.iter().filter(|e| e.role == ROLE_VERIFICATION).count()
}

#[tokio::test]
async fn still_there_then_gone_each_as_a_record_of_its_own() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    let first = retest(&r.sec, &f.id).await;
    assert_eq!((first.result.as_str(), first.check_version), ("still_there", 1));
    assert_eq!(first.tool_version, env!("CARGO_PKG_VERSION"));
    assert_eq!((only(&r).state.as_str(), snapshots(&only(&r))), ("open", 1));
    put(&dir, "config.py", "GITHUB = None\n");
    r.pass(60);
    let second = retest(&r.sec, &f.id).await;
    assert_eq!(second.result, "gone");
    let after = only(&r);
    assert_eq!((after.state.as_str(), after.retests_total, snapshots(&after)), ("fixed", 2, 2));
    assert_eq!(after.retests, vec![second, first], "newest first, and the first record is as it was");
    // A retest that finds it again opens it.
    put(&dir, "config.py", &format!("GITHUB = \"{}\"\n", token()));
    r.pass(60);
    assert_eq!(retest(&r.sec, &f.id).await.result, "still_there");
    assert_eq!(only(&r).state, "open");
    assert!(r.records.kept.lock().unwrap().iter().any(|a| a["retest"] == f.id.as_str() && a["phase"] == "start"), "the audit record names the retest");
}

#[tokio::test]
async fn a_retest_that_could_not_look_changes_nothing_and_says_why() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    // The place was not read: the file is binary now.
    put(&dir, "config.py", "GITHUB\u{0}\n");
    let unread = retest(&r.sec, &f.id).await;
    assert_eq!((unread.result.as_str(), unread.reason.as_str()), ("not_checked", "the check did not read the place this time"));
    assert_eq!(only(&r).state, "open");
    // The check failed: git cannot read its index.
    std::fs::write(dir.join(".git/index"), "broken").unwrap();
    let failed = retest(&r.sec, &f.id).await;
    assert!(failed.result == "not_checked" && failed.reason.starts_with("the check was failed: "), "{failed:?}");
    assert_eq!(only(&r).state, "open");
    // The check was skipped: no sandbox here.
    let mut without = deps(r.dir.path(), &r.net, &r.clock, &r.settings, &r.records);
    without.sandbox = Arc::new(NoSandbox);
    let other = SecCheck::new(without).unwrap();
    let skipped = retest(&other, &f.id).await;
    assert!(skipped.result == "not_checked" && skipped.reason.starts_with("the check was skipped: "), "{skipped:?}");
    let after = only(&r);
    assert_eq!((after.state.as_str(), after.retests_total, snapshots(&after)), ("open", 3, 3));
}

#[tokio::test]
async fn an_accepted_finding_stays_accepted_until_it_is_gone() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    r.sec.store.set_state(&f.id, "accepted", Some("known"), Some("2027-02-01"), r.sec.now()).unwrap();
    assert_eq!(retest(&r.sec, &f.id).await.result, "still_there");
    assert_eq!(only(&r).state, "accepted");
    put(&dir, "config.py", "GITHUB\u{0}\n");
    assert_eq!(retest(&r.sec, &f.id).await.result, "not_checked");
    assert_eq!(only(&r).state, "accepted");
    put(&dir, "config.py", "GITHUB = None\n");
    assert_eq!(retest(&r.sec, &f.id).await.result, "gone");
    assert_eq!(only(&r).state, "fixed");
}

#[tokio::test]
async fn stop_ends_a_retest_as_not_checked() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    // git waits on a pipe nobody writes.
    std::fs::remove_file(dir.join(".git/index")).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(dir.join(".git/index")).status().unwrap().success());
    let started = r.sec.retest(&f.id, "owner").await.unwrap();
    assert_eq!(r.sec.retest(&f.id, "owner").await.err().unwrap().code, "busy");
    r.sec.stop(&started.run_id).unwrap();
    started.done.await.unwrap();
    let after = only(&r);
    assert_eq!((after.state.as_str(), after.retests_total), ("open", 1));
    assert_eq!((after.retests[0].result.as_str(), after.retests[0].reason.as_str()), ("not_checked", "the check was skipped: stopped"));
}

#[tokio::test]
async fn a_refused_retest_leaves_no_record() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    r.owner_sets(serde_json::json!({"enabled": false}));
    assert_eq!(r.sec.retest(&f.id, "owner").await.err().unwrap().code, "off");
    r.owner_sets(serde_json::json!({"enabled": true}));
    r.records.broken.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(r.sec.retest(&f.id, "owner").await.err().unwrap().code, "audit_failed");
    r.records.broken.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(only(&r).retests_total, 0);
    // The target leaves the list without its findings.
    r.settings.write().unwrap().patch(serde_json::json!({"seccheck": {"targets": []}})).unwrap();
    r.sec.seal_current();
    let gone = r.sec.retest(&f.id, "owner").await.err().unwrap();
    assert_eq!((gone.code, gone.message.as_str()), ("not_found", "no target of the list has this id"));
}

#[tokio::test]
async fn a_finding_of_a_removed_target_cannot_be_retested_and_its_records_go() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    retest(&r.sec, &f.id).await;
    r.sec.remove_target(&f.target).unwrap();
    let gone = r.sec.retest(&f.id, "owner").await.err().unwrap();
    assert_eq!((gone.code, gone.message.as_str()), ("not_found", "no finding has this id"));
    let left: i64 = r.sec.store.conn().query_row("SELECT (SELECT COUNT(*) FROM retests) + (SELECT COUNT(*) FROM retest_totals)", [], |row| row.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn fifty_records_of_a_finding_are_kept_and_all_are_counted() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let mut skipped = Report::ended(Outcome::Skipped("stopped".into()));
    skipped.note = None;
    for i in 0..KEPT + 5 {
        r.sec.retest_ended(&f, 1, &format!("r_{i}"), &skipped, Some(&skipped.outcome), r.sec.now() + i as i64);
    }
    let after = only(&r);
    assert_eq!((after.retests.len(), after.retests_total, snapshots(&after)), (KEPT, KEPT as i64 + 5, KEPT));
    assert_eq!((after.retests[0].run.as_str(), after.retests[KEPT - 1].run.as_str()), ("r_54", "r_5"), "the oldest went");
    let files: usize = std::fs::read_dir(r.dir.path().join("data/seccheck/evidence")).unwrap().map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count()).sum();
    assert_eq!(files, KEPT + 1, "the snapshots of the records that went are gone, the proof stays");
}
