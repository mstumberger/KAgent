//! `secrets-history` (security-checks.md sections 16.3 and 16.6): a secret a later commit removed, one still in the files, merges,
//! a history over its limit.

use std::path::{Path, PathBuf};

use kagent_core::testkit::write_program;
use serde_json::json;

use super::checks::Outcome;
use super::code::{Limits, NO_SANDBOX};
use super::code_history::unquoted;
use super::test_rig::rig;
use super::tests_code::{password, token};
use super::tests_code_runs::{direct, git, nowhere, planted, put, NoSandbox};
use super::tests_runs::run;
use super::tests_tool::desk;

fn commit(dir: &Path) {
    git(dir, "commit", &["-q", "--allow-empty", "-m", "c"]);
}

fn head(dir: &Path) -> String {
    let out = super::git::command(dir, "rev-parse", &["HEAD"]).unwrap().output().unwrap();
    String::from_utf8_lossy(&out.stdout).chars().take(12).collect()
}

#[test]
fn a_quoted_name_of_a_patch_header_is_read_back() {
    assert_eq!(unquoted(br#""b/a\nb\t\"c\033.py""#), b"b/a\nb\t\"c\x1b.py");
    assert_eq!(unquoted(b"b/with space.py\t"), b"b/with space.py");
}

#[tokio::test]
async fn a_secret_a_later_commit_removed_is_found_and_its_value_is_nowhere() {
    for local in [true, false] {
        let d = desk(local).await;
        let t = planted(&d.r, "work", &[("src/old.py", &format!("x = 1\nDB_PASSWORD = \"{}\"\n", password())), ("now.py", &format!("key = \"{}\"\n", token()))]);
        let dir = PathBuf::from(&t.value);
        commit(&dir);
        let added = head(&dir);
        put(&dir, "src/old.py", "x = 1\n");
        commit(&dir);
        let (_, _, ran) = d.chat(json!({"action": "run", "target": t.id, "check": "secrets-history"})).await;
        let (_, _, report) = d.chat(json!({"action": "report"})).await;
        let found = d.r.sec.store.findings(Some(&t.id), None, d.r.sec.now()).unwrap();
        let shape: Vec<(&str, &str)> = found.iter().map(|f| (f.severity.as_str(), f.place.split(" [").next().unwrap())).collect();
        assert_eq!(shape, [("high", format!("src/old.py:2 (commit {added})").as_str()), ("info", format!("now.py:1 (commit {added})").as_str())]);
        assert!(found[1].title.contains("also in the current files"), "{}", found[1].title);
        nowhere(&d.r, &t.id, &[password(), token()], &[ran, report]).await;
    }
}

#[tokio::test]
async fn a_merge_adds_only_what_neither_side_had_and_a_branch_is_read_too() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", "x = 1\n")]);
    let dir = PathBuf::from(&t.value);
    commit(&dir);
    git(&dir, "branch", &["side"]);
    put(&dir, "a.py", "x = 2\n");
    commit(&dir);
    git(&dir, "checkout", &["-q", "side"]);
    put(&dir, "b.py", &format!("key = \"{}\"\n", token()));
    commit(&dir);
    let on_side = head(&dir);
    git(&dir, "checkout", &["-q", "-"]);
    git(&dir, "merge", &["-q", "--no-commit", "--no-ff", "side"]);
    // Written while merging: in neither parent.
    put(&dir, "a.py", &format!("x = 2\nPASSWORD = \"{}\"\n", password()));
    commit(&dir);
    let merge = head(&dir);
    assert_eq!(run(&r, &t.id, "secrets-history").await.unwrap(), Outcome::Ran);
    let places: Vec<String> = r.sec.store.findings(None, None, r.sec.now()).unwrap().into_iter().map(|f| f.place).collect();
    assert_eq!(places.len(), 2, "{places:?}");
    assert!(places.iter().any(|p| p.starts_with(&format!("b.py:1 (commit {on_side})"))) && places.iter().any(|p| p.starts_with(&format!("a.py:2 (commit {merge})"))), "{places:?}");
}

#[tokio::test]
async fn nothing_of_the_repository_runs_and_attributes_hide_nothing() {
    let r = rig();
    // `diff=x` names the program; being last it also undoes `-diff`, which the next test has alone.
    let t = planted(&r, "work", &[(".gitattributes", "*.py -diff diff=x\n"), ("a.py", &format!("key = \"{}\"\n", token()))]);
    let dir = PathBuf::from(&t.value);
    let marker = r.dir.path().join("ran");
    let program = r.dir.path().join("marker");
    write_program(&program, format!("#!/bin/sh\ntouch '{}'\n", marker.display()));
    for key in ["core.pager", "core.fsmonitor", "diff.external", "diff.x.textconv"] {
        git(&dir, "config", &[key, &program.display().to_string()]);
    }
    commit(&dir);
    let report = direct(&r, &t, "secrets-history", |_| {}).await;
    assert_eq!((report.outcome, report.found.len()), (Outcome::Ran, 1), "a file marked binary by its attributes is still read");
    // The same argv without the sandbox, where the marker could be reached: its own flags keep the program away.
    let argv = kagent_core::gitsafe::argv(&dir, &[], "log", &["--all", "-p"]).unwrap();
    assert!(std::process::Command::new(&argv[0]).args(&argv[1..]).output().unwrap().status.success());
    assert!(!marker.exists(), "no program of the repository ran");
}

#[tokio::test]
async fn a_file_the_repository_calls_binary_is_read_and_a_real_binary_is_counted() {
    for (what, attributes, setting) in [("the top folder", Some(".gitattributes"), None), ("a lower folder", Some("src/.gitattributes"), None), ("the configuration", None, Some("diff.default.binary"))] {
        let r = rig();
        let t = planted(&r, "work", &[("src/a.py", &format!("key = \"{}\"\n", token())), ("real.bin", "a\0b\n")]);
        let dir = PathBuf::from(&t.value);
        if let Some(file) = attributes {
            put(&dir, file, "*.py -diff\n");
        }
        if let Some(key) = setting {
            git(&dir, "config", &[key, "true"]);
        }
        commit(&dir);
        let plain = super::git::command(&dir, "log", &["--all", "-p"]).unwrap().output().unwrap();
        assert!(!String::from_utf8_lossy(&plain.stdout).contains("+key = "), "{what}: outside the sandbox it hides the file");
        // A linked worktree has its own git folder; the history is the same.
        let linked = r.home.join("linked");
        git(&dir, "worktree", &["add", "-q", linked.to_str().unwrap()]);
        let linked = r.sec.add_target(super::settings::Kind::Repo, linked.to_str().unwrap(), None).unwrap();
        for t in [&t, &linked] {
            let report = direct(&r, t, "secrets-history", |_| {}).await;
            assert_eq!((report.outcome, report.found.len()), (Outcome::Ran, 1), "{what}");
            let note = report.note.unwrap();
            assert!(note.contains("1 binary changes not read"), "{what}: {note}");
        }
    }
}

#[tokio::test]
async fn a_history_too_large_shallow_or_without_a_sandbox_never_reads_as_clean() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", &format!("key = \"{}\"\n", token()))]);
    let dir = PathBuf::from(&t.value);
    assert_eq!(run(&r, &t.id, "secrets-history").await.unwrap(), Outcome::Ran, "no commit yet: nothing to read");
    commit(&dir);
    run(&r, &t.id, "secrets-history").await.unwrap();
    let small = direct(&r, &t, "secrets-history", |c| c.limits = Limits { patch: 20, ..c.limits }).await;
    assert!(matches!(&small.outcome, Outcome::Failed(why) if why.contains("too large")), "{:?}", small.outcome);
    let none = direct(&r, &t, "secrets-history", |c| c.sandbox = std::sync::Arc::new(NoSandbox)).await;
    assert_eq!(none.outcome, Outcome::Skipped(NO_SANDBOX.into()));
    std::fs::write(dir.join(".git/shallow"), format!("{}\n", "0".repeat(40))).unwrap();
    let shallow = direct(&r, &t, "secrets-history", |_| {}).await;
    assert!(matches!(shallow.outcome, Outcome::Failed(_)), "{:?}", shallow.outcome);
    for report in [small, none, shallow] {
        r.sec.store.apply(&t.id, "secrets-history", &report, r.sec.now()).unwrap();
    }
    assert_eq!(r.sec.store.findings(None, Some("open"), r.sec.now()).unwrap().len(), 1, "nothing was fixed");
}

#[tokio::test]
async fn info_symlink_is_refused() {
    let r = rig();
    let t = planted(&r, "work", &[("evil/attributes", "* -diff\n"), ("a.py", &format!("key = \"{}\"\n", token()))]);
    let dir = PathBuf::from(&t.value);
    commit(&dir);
    put(&dir, "a.py", "key = None\n");
    commit(&dir);
    std::fs::remove_dir_all(dir.join(".git/info")).unwrap();
    std::os::unix::fs::symlink("../evil", dir.join(".git/info")).unwrap();
    let report = direct(&r, &t, "secrets-history", |_| {}).await;
    assert!(matches!(&report.outcome, Outcome::Failed(why) if why.contains(".git")), "{:?} with {} findings", report.outcome, report.found.len());
}

#[tokio::test]
async fn a_graft_hides_no_history() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", &format!("key = \"{}\"\n", token()))]);
    let dir = PathBuf::from(&t.value);
    commit(&dir);
    put(&dir, "a.py", "key = None\n");
    commit(&dir);
    let out = super::git::command(&dir, "rev-parse", &["HEAD"]).unwrap().output().unwrap();
    std::fs::create_dir_all(dir.join(".git/info")).unwrap();
    // The last commit said to have no parent.
    std::fs::write(dir.join(".git/info/grafts"), &out.stdout).unwrap();
    let count = super::git::command(&dir, "rev-list", &["--count", "HEAD"]).unwrap().output().unwrap();
    assert_eq!(count.stdout, b"1\n", "outside the sandbox the graft counts");
    let report = direct(&r, &t, "secrets-history", |_| {}).await;
    assert_eq!((report.outcome, report.found.len()), (Outcome::Ran, 1));
}

#[tokio::test]
async fn history_without_prlimit() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", "x = 1\n")]);
    for check in ["secrets", "secrets-history", "files"] {
        let report = direct(&r, &t, check, |c| c.prlimit = None).await;
        assert_eq!(report.outcome, Outcome::Skipped(NO_SANDBOX.into()), "{check}");
    }
}

/// The sandbox of this machine, said to have no working systemd scope.
struct NoScope;

#[async_trait::async_trait]
impl super::code::SandboxProbe for NoScope {
    async fn probe(&self) -> kagent_core::sandbox::Probe {
        let probe = super::code::SandboxProbe::probe(&*super::test_rig::sandbox()).await;
        kagent_core::sandbox::Probe { scope: false, ..probe }
    }
}

#[tokio::test]
async fn the_history_is_read_without_a_scope_too() {
    let r = rig();
    let t = planted(&r, "work", &[("a.py", &format!("key = \"{}\"\n", token()))]);
    commit(Path::new(&t.value));
    let report = direct(&r, &t, "secrets-history", |c| c.sandbox = std::sync::Arc::new(NoScope)).await;
    assert_eq!((report.outcome, report.found.len()), (Outcome::Ran, 1));
}

#[tokio::test]
async fn a_sha256_repository_is_read() {
    let r = rig();
    let dir = r.home.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, "init", &["-q", "--object-format=sha256"]);
    put(&dir, ".gitattributes", "*.py -diff\n");
    put(&dir, "a.py", &format!("key = \"{}\"\n", token()));
    commit(&dir);
    let added = head(&dir);
    put(&dir, "a.py", "key = None\n");
    commit(&dir);
    let t = r.sec.add_target(super::settings::Kind::Repo, dir.to_str().unwrap(), None).unwrap();
    for (check, found) in [("secrets", 0), ("files", 0), ("secrets-history", 1)] {
        let report = direct(&r, &t, check, |_| {}).await;
        assert_eq!((report.outcome, report.found.len()), (Outcome::Ran, found), "{check}");
        assert!(report.found.iter().all(|f| f.place.starts_with(&format!("a.py:1 (commit {added})"))));
    }
}
