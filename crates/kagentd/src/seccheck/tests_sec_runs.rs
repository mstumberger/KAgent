//! A check that saw nothing is not clean (security review of the core, commit 1).

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::tool::{CallSite, Tool, ToolContext};
use serde_json::json;

use super::checks::{Found, Outcome, Report};
use super::settings::Kind;
use super::test_rig::{rig, Rig};
use super::tests_runs::{repo, run};
use super::tool::{SecCell, SecurityCheckTool};

fn git(dir: &Path, sub: &str, args: &[&str]) {
    let out = kagent_core::gitsafe::command(dir, sub, args).unwrap().output().unwrap();
    assert!(out.status.success(), "git {sub}: {}", String::from_utf8_lossy(&out.stderr));
}

fn commit(dir: &Path) {
    git(dir, "-c", &["user.name=t", "-c", "user.email=t@example.org", "commit", "-qm", "c"]);
}

fn open_findings(r: &Rig) -> usize {
    r.sec.store.findings(None, Some("open"), r.sec.now()).unwrap().len()
}

/// Point 1.
#[tokio::test]
async fn a_missing_or_emptied_index_fails_the_check_and_changes_no_finding() {
    let r = rig();
    let t = repo(&r, "work", &[".env"]);
    let dir = Path::new(&t.value);
    commit(dir);
    assert_eq!(run(&r, &t.id, "files").await.unwrap(), Outcome::Ran);
    std::fs::remove_file(dir.join(".git/index")).unwrap();
    let outcome = run(&r, &t.id, "files").await.unwrap();
    assert_eq!(outcome, Outcome::Failed("the index is missing or empty".into()));
    assert_eq!(open_findings(&r), 1, "nothing became fixed");
}

#[tokio::test]
async fn a_repository_with_nothing_in_it_ran_with_no_files() {
    let r = rig();
    let t = repo(&r, "new", &[]);
    assert_eq!(run(&r, &t.id, "files").await.unwrap(), Outcome::Ran);
    commit_empty(Path::new(&t.value));
    assert_eq!(run(&r, &t.id, "files").await.unwrap(), Outcome::Ran, "a commit with an empty tree");
}

fn commit_empty(dir: &Path) {
    git(dir, "-c", &["user.name=t", "-c", "user.email=t@example.org", "commit", "-qm", "c", "--allow-empty"]);
}

/// Point 10.
#[tokio::test]
async fn an_empty_or_broken_git_folder_does_not_reach_a_parent_repository() {
    let r = rig();
    git(&r.home, "init", &["-q"]);
    std::fs::create_dir_all(r.home.join("hollow/.git")).unwrap();
    let add = r.sec.add_target(Kind::Repo, r.home.join("hollow").to_str().unwrap(), None);
    assert_eq!(add.unwrap_err().code, "bad_target");
    let t = repo(&r, "work", &[".env"]);
    std::fs::remove_dir_all(Path::new(&t.value).join(".git")).unwrap();
    std::fs::create_dir_all(Path::new(&t.value).join(".git")).unwrap();
    assert_eq!(run(&r, &t.id, "files").await.unwrap_err().code, "not_proven", "before a run");
    assert_eq!(r.sec.verify(&t.id, "owner").await.unwrap_err().code, "not_proven", "at Verify");
}

/// Point 16.
#[tokio::test]
async fn two_names_that_are_not_utf8_are_two_findings() {
    let r = rig();
    let t = repo(&r, "work", &[]);
    let dir = Path::new(&t.value);
    for name in [b"\xff.pem".as_slice(), b"\xfe.pem"] {
        std::fs::write(dir.join(OsStr::from_bytes(name)), "made up\n").unwrap();
        std::fs::set_permissions(dir.join(OsStr::from_bytes(name)), std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    git(dir, "add", &["-A"]);
    run(&r, &t.id, "files").await.unwrap();
    assert_eq!(open_findings(&r), 2);
    let files = r.sec.store.assets(Some(&t.id)).unwrap().into_iter().filter(|a| a.kind == "file").count();
    assert_eq!(files, 2);
}

/// Point 4.
#[tokio::test]
async fn more_than_1000_flagged_files_fail_the_run_and_store_nothing() {
    let r = rig();
    let t = repo(&r, "work", &[]);
    let dir = Path::new(&t.value);
    for i in 0..1001 {
        std::fs::write(dir.join(format!("k{i}.pem")), "").unwrap();
        std::fs::set_permissions(dir.join(format!("k{i}.pem")), std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    git(dir, "add", &["-A"]);
    assert_eq!(run(&r, &t.id, "files").await.unwrap(), Outcome::Failed("too many findings: 1001".into()));
    assert!(r.sec.store.findings(None, None, r.sec.now()).unwrap().is_empty() && r.sec.store.assets(None).unwrap().is_empty());
}

#[test]
fn the_findings_of_a_run_are_stored_all_or_none() {
    let r = rig();
    r.sec.store.conn().execute_batch("CREATE TRIGGER second BEFORE INSERT ON findings WHEN (SELECT COUNT(*) FROM findings) >= 1 BEGIN SELECT RAISE(ABORT, 'no'); END;").unwrap();
    let found = |p: &str| Found { severity: "medium", title: "t", place: p.into(), raw: p.into(), caveat: "c", fix: "f", evidence: p.into(), asset: "file" };
    let report = Report { found: vec![found("a.pem"), found("b.pem")], ..Report::ended(Outcome::Ran) };
    assert!(r.sec.store.apply("t_1", "files", &report, r.sec.now()).is_err());
    assert!(r.sec.store.findings(None, None, r.sec.now()).unwrap().is_empty());
}

/// A repository whose index is a pipe nobody writes: git waits for ever.
fn stuck(r: &Rig) -> super::settings::Target {
    let t = repo(r, "work", &[".env"]);
    let index = Path::new(&t.value).join(".git/index");
    std::fs::remove_file(&index).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&index).status().unwrap().success());
    t
}

async fn freed(r: &Rig, target: &str) -> bool {
    for _ in 0..200 {
        if !r.sec.is_running(target) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// Point 5: the limit around every check.
#[tokio::test]
async fn a_check_that_never_ends_fails_within_the_limit_and_frees_the_target() {
    let r = rig();
    let t = stuck(&r);
    r.sec.limit_ms.store(300, Ordering::SeqCst);
    let started = r.sec.start(&t.id, "files", "owner").await.unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(10), started.done).await.expect("the check ends by itself").unwrap();
    assert_eq!(ended.outcome, Outcome::Failed("took too long".into()));
    assert!(freed(&r, &t.id).await);
}

/// Point 5: a call of the tool that is given up stops its run.
#[tokio::test]
async fn a_tool_call_that_times_out_stops_its_run() {
    let r = rig();
    let t = stuck(&r);
    let cell: SecCell = Default::default();
    let _ = cell.set(r.sec.clone());
    let sessions = kagent_core::session::SessionStore::new(r.dir.path().join("sessions")).unwrap();
    let session = sessions.create("checks").await.unwrap().id;
    let tool = SecurityCheckTool::new(cell, Arc::new(|_| true)).with_sessions(sessions);
    let input = json!({"action": "run", "target": t.id, "check": "files"});
    tool.assess_for(&input, &CallSite { session_id: &session, call_id: "c", origin: kagent_core::permission::Origin::Chat, started_by: None });
    let ctx = ToolContext { cancel: Default::default(), timeout: Duration::from_secs(1), privilege: kagent_core::tool::PrivilegeMethod::None, max_output_bytes: 100_000, session_id: session.clone(), call_id: "c".into(), services: None };
    assert!(tokio::time::timeout(Duration::from_millis(500), tool.call(input, ctx)).await.is_err(), "still running when given up");
    assert!(freed(&r, &t.id).await, "the run went on");
}
