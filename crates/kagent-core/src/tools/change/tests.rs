//! Unit tests of the change tools (moved from change.rs).

use super::*;
use super::package::search_reply;
use crate::platform::packages::valid_name as valid_pkg;
use std::sync::Arc;
use crate::tool::ToolServices;

fn result(code: i32, stdout: &str, stderr: &str) -> super::super::exec::ExecResult {
    super::super::exec::ExecResult { code: Some(code), stdout: stdout.into(), stderr: stderr.into(), ..Default::default() }
}

#[test]
fn package_search_says_failed_and_says_cut() {
    let none = search_reply(&result(0, "", ""));
    assert_eq!((none.is_error, none.content.as_str()), (false, "no packages found"));
    let failed = search_reply(&result(100, "", "E: The repository is not signed"));
    assert!(failed.is_error && failed.content.contains("the package search failed, so this is not \"no packages found\"") && failed.content.contains("not signed"), "{}", failed.content);
    let many = (1..=45).map(|i| format!("pkg{i}")).collect::<Vec<_>>().join("\n");
    let cut = search_reply(&result(0, &many, ""));
    assert!(cut.content.ends_with("pkg40\n... 5 more not shown (search for a longer name)"), "{}", cut.content);
    assert!(!search_reply(&result(0, "pkg1\n", "")).content.contains("more not shown"));
}

#[test]
fn root_allowlist_and_pkg_names() {
    assert!(root_editable("/etc/sysctl.d/99-kagent.conf"));
    assert!(root_editable("/etc/systemd/system/docker.service.d/kagent-limits.conf"));
    assert!(!root_editable("/etc/passwd"));
    assert!(!root_editable("/etc/modprobe.d/kagent-x.conf/../../passwd"));
    assert!(valid_pkg("htop") && valid_pkg("g++-13") && !valid_pkg("-o=x") && valid_pkg("NetworkManager") && !valid_pkg("a b"));
}

#[test]
fn diff_shows_line_and_changes() {
    let d = replacement_diff("a\nb\nc\n", "b", "B");
    assert!(d.starts_with("@@ line 2 @@") && d.contains("-b\n+B"), "{d}");
}

#[test]
fn home_paths_only() {
    let home = std::env::var("HOME").unwrap();
    assert!(home_path("~/x-kagent-test.txt").is_some());
    assert!(home_path(&format!("{home}/../../etc/passwd")).is_none());
    assert!(home_path("/etc/passwd").is_none());
}

/// tools.md section 4: `write` is `write_file` under the name Claude Code's models use.
#[tokio::test]
async fn the_write_alias_takes_path_or_file_path_and_writes() {
    let dir = tempfile::tempdir_in(home()).unwrap();
    let file = dir.path().join("out.txt");
    let jdir = tempfile::tempdir().unwrap();
    let journal = Arc::new(crate::journal::ChangeJournal::new(jdir.path()).unwrap());
    let services = Arc::new(ToolServices::new(journal, Arc::new(crate::tools::privop::PrivClient::direct("/unused"))));
    let mut ctx = super::super::root_tests::ctx(services);
    ctx.session_id = "write-alias-test".into();
    let write = Write::new();
    assert_eq!((write.contract().name.as_str(), crate::tools::group_of("write")), ("write", "files"));
    let out = write.call(json!({"content": "hello", "file_path": file.display().to_string()}), ctx.clone()).await.unwrap();
    assert!(!out.is_error, "{:?}", out.content);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello", "file_path writes");
    let out = write.call(json!({"content": "world", "path": file.display().to_string()}), ctx.clone()).await.unwrap();
    assert!(!out.is_error, "{:?}", out.content);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "world", "path writes");
    let bad = write.call(json!({"content": "x"}), ctx).await.unwrap();
    assert!(bad.is_error && bad.content.contains("needs `path`"), "{:?}", bad.content);
}

/// agent-loop.md C.2: a file that changed on disk since the session read it is not written over.
#[tokio::test]
async fn a_file_changed_since_it_was_read_is_not_edited_or_overwritten() {
    let dir = tempfile::tempdir_in(home()).unwrap();
    let file = dir.path().join("config.txt");
    std::fs::write(&file, "alpha beta").unwrap();
    let path = file.display().to_string();
    let mut ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 10_000);
    ctx.session_id = "change-test-stale".into();
    super::super::seen::remember(&ctx.session_id, &path);
    // Someone else changes it.
    std::fs::write(&file, "alpha gamma").unwrap();
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(30)).unwrap();
    let expected = format!("not done: {path} changed on disk since you read it, so nothing was written. Next: read it again with read_file, then make the change.");
    let edit = EditFile::new().call(json!({"path": path, "old": "alpha", "new": "omega"}), ctx.clone()).await.unwrap();
    assert_eq!((edit.kind, edit.content.as_str()), (crate::tool::ResultKind::NotDone, expected.as_str()));
    let write = WriteFile::new().call(json!({"path": path, "content": "x"}), ctx.clone()).await.unwrap();
    assert_eq!(write.content, expected);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "alpha gamma", "nothing was written");
    // A file the session never read is not checked.
    let other = dir.path().join("other.txt");
    std::fs::write(&other, "x").unwrap();
    assert!(!super::super::seen::stale(&ctx.session_id, &other.display().to_string()));
}
