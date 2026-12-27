//! A workflow worker's file tools (workflows.md section 29.6, security work): the real `write_file`, `edit_file`, `read_file`,
//! `list_dir` and `search_files`, called with the worker's box in scope as the dispatch scopes it. Temporary folders only: a task
//! folder, a folder outside it and a fake home with a planted secret (never the real home).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kagent_core::journal::ChangeJournal;
use kagent_core::sandbox::checks::State;
use kagent_core::sandbox::grants::Forbidden;
use kagent_core::sandbox::worker::{Commands, WorkerBox, CURRENT};
use kagent_core::tool::{ToolContext, ToolOutput, ToolServices};
use kagent_core::tools::builtin_registry;
use kagent_core::tools::privop::PrivClient;
use serde_json::{json, Value};

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
    home: PathBuf,
    journal: Arc<ChangeJournal>,
    wbox: WorkerBox,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let (root, outside, home) = (base.join("wt"), base.join("outside"), base.join("home"));
    for d in [root.join("src"), outside.clone(), home.join(".ssh"), base.join("journal")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(root.join("src/lib.rs"), "fn a() {}\n").unwrap();
    std::fs::write(outside.join("keep.txt"), "the owner's\n").unwrap();
    std::fs::write(home.join(".ssh/id_ed25519"), "SECRET-KEY\n").unwrap();
    let journal = Arc::new(ChangeJournal::new(base.join("journal")).unwrap());
    let state: kagent_core::sandbox::worker::StateSource = Arc::new(|| Box::pin(async { State::unavailable("not used by the file tools") }));
    let wbox = WorkerBox { root: root.clone(), project: root.clone(), commands: Commands::Unsandboxed, coder_files: false, forbidden: Forbidden::new(&home, &[]), state, missing: None, protected: None };
    Rig { _dir: dir, root, outside, home, journal, wbox }
}

impl Rig {
    async fn call(&self, tool: &str, input: Value) -> ToolOutput {
        let mut c = ToolContext::standalone(Duration::from_secs(20), 64_000);
        c.session_id = "worker".into();
        c.call_id = "c1".into();
        c.services = Some(Arc::new(ToolServices::new(self.journal.clone(), Arc::new(PrivClient::with_path("/nonexistent/kagent-priv")))));
        let reg = builtin_registry();
        let t = reg.get(tool).unwrap();
        CURRENT.scope(Some(self.wbox.clone()), t.call(input, c)).await.unwrap()
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

#[tokio::test]
async fn a_worker_writes_and_edits_inside_its_folder_and_the_journal_has_it() {
    let r = rig();
    let w = r.call("write_file", json!({"path": "src/new.rs", "content": "fn b() {}\n", "mode": "create"})).await;
    assert!(!w.is_error, "{}", w.content);
    assert_eq!(std::fs::read_to_string(r.root.join("src/new.rs")).unwrap(), "fn b() {}\n", "a relative path is the task folder's");
    let w = r.call("write", json!({"file_path": s(&r.root.join("src/new.rs")), "content": "fn c() {}\n"})).await;
    assert!(!w.is_error, "{}", w.content);
    let e = r.call("edit_file", json!({"path": "src/lib.rs", "old": "fn a()", "new": "fn z()"})).await;
    assert!(!e.is_error && e.content.contains("+fn z()"), "{}", e.content);
    assert_eq!(std::fs::read_to_string(r.root.join("src/lib.rs")).unwrap(), "fn z() {}\n");
    assert_eq!(r.journal.list(10).len(), 3, "each change is journalled and can be undone");
}

#[tokio::test]
async fn a_worker_cannot_write_outside_through_a_path_a_dotdot_a_symlink_or_git() {
    let r = rig();
    std::os::unix::fs::symlink(&r.outside, r.root.join("out")).unwrap();
    std::os::unix::fs::symlink(r.outside.join("keep.txt"), r.root.join("src/keep.txt")).unwrap();
    std::fs::create_dir_all(r.root.join(".git/hooks")).unwrap();
    for (tool, input, why) in [
        ("write_file", json!({"path": s(&r.outside.join("keep.txt")), "content": "pwned"}), "outside the task's folder"),
        ("write_file", json!({"path": "src/../../outside/keep.txt", "content": "pwned"}), "`..`"),
        ("write_file", json!({"path": "out/keep.txt", "content": "pwned"}), "symlink"),
        ("write_file", json!({"path": "out/new.txt", "content": "pwned"}), "symlink"),
        ("write", json!({"path": "src/keep.txt", "content": "pwned"}), "symlink"),
        ("edit_file", json!({"path": "src/keep.txt", "old": "the", "new": "pwned"}), "symlink"),
        ("write_file", json!({"path": ".git/hooks/pre-commit", "content": "#!/bin/sh\ntouch /tmp/x\n"}), "under .git"),
        ("edit_file", json!({"path": "/etc/sysctl.d/99-kagent.conf", "old": "a", "new": "b"}), "outside the task's folder"),
    ] {
        let out = r.call(tool, input.clone()).await;
        assert!(out.is_error && out.content.contains(why), "{tool} {input}: {}", out.content);
    }
    assert_eq!(std::fs::read_to_string(r.outside.join("keep.txt")).unwrap(), "the owner's\n");
    assert!(!r.outside.join("new.txt").exists() && !r.root.join(".git/hooks/pre-commit").exists());
    assert!(r.journal.list(10).is_empty(), "nothing was changed");
}

#[tokio::test]
async fn a_worker_never_reads_the_deny_list_even_through_a_symlink() {
    let r = rig();
    std::os::unix::fs::symlink(r.home.join(".ssh/id_ed25519"), r.root.join("notes.txt")).unwrap();
    for (tool, input) in [
        ("read_file", json!({"path": "notes.txt"})),
        ("read_file", json!({"path": s(&r.home.join(".ssh/id_ed25519"))})),
        ("list_dir", json!({"path": s(&r.home.join(".ssh")), "hidden": true})),
        ("search_files", json!({"pattern": "SECRET", "path": s(&r.home)})),
    ] {
        let out = r.call(tool, input.clone()).await;
        assert!(out.is_error && out.content.contains("never reads") && !out.content.contains("SECRET-KEY"), "{tool} {input}: {}", out.content);
    }
    let out = r.call("read_file", json!({"path": "src/lib.rs"})).await;
    assert!(!out.is_error && out.content.contains("fn a() {}"), "{}", out.content);
    let out = r.call("list_dir", json!({"path": "."})).await;
    assert!(!out.is_error && out.content.starts_with(&s(&r.root)) && out.content.contains("src"), "{}", out.content);
}

#[tokio::test]
async fn a_workers_search_runs_on_the_folder_it_checked_and_names_it_by_its_path() {
    let r = rig();
    let out = r.call("search_files", json!({"pattern": "fn a"})).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains(&format!("{}/src/lib.rs:1:fn a() {{}}", s(&r.root))), "the task folder by default, rows by the real path: {}", out.content);
    assert!(!out.content.contains("/proc/"), "{}", out.content);
}

/// Run `tool` on a FIFO in the task's folder on a runtime thread of its own; a call that blocks is released by opening the FIFO's other
/// end, so a failing test ends instead of hanging.
async fn on_a_fifo(r: &Rig, tool: &str, input: Value, fifo: &Path) -> Option<ToolOutput> {
    let (journal, wbox, input, tool) = (r.journal.clone(), r.wbox.clone(), input.clone(), tool.to_string());
    let task = tokio::spawn(async move {
        let mut c = ToolContext::standalone(Duration::from_secs(20), 64_000);
        c.session_id = "worker".into();
        c.services = Some(Arc::new(ToolServices::new(journal, Arc::new(PrivClient::with_path("/nonexistent/kagent-priv")))));
        let reg = builtin_registry();
        let t = reg.get(&tool).unwrap();
        CURRENT.scope(Some(wbox), t.call(input, c)).await.unwrap()
    });
    match tokio::time::timeout(Duration::from_secs(5), task).await {
        Ok(out) => Some(out.unwrap()),
        Err(_) => {
            // Release the blocked open: the other end of the FIFO, both ways.
            let _ = std::fs::OpenOptions::new().read(true).write(true).open(fifo);
            None
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fifo_in_the_folder_blocks_no_thread_of_the_daemon() {
    let r = rig();
    let fifo = r.root.join("pipe");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    for (tool, input) in [
        ("read_file", json!({"path": "pipe"})),
        ("write_file", json!({"path": "pipe", "content": "x"})),
        ("edit_file", json!({"path": "pipe", "old": "a", "new": "b"})),
        ("write_file", json!({"path": "pipe", "content": "x", "mode": "append"})),
    ] {
        let out = on_a_fifo(&r, tool, input.clone(), &fifo).await.unwrap_or_else(|| panic!("{tool} {input} blocked on a FIFO"));
        assert!(out.is_error && out.content.contains("not a regular file"), "{tool} {input}: {}", out.content);
    }
}

#[tokio::test]
async fn a_file_over_the_limit_is_refused_not_cut() {
    let r = rig();
    let big = "a".repeat(17 * 1024 * 1024);
    std::fs::write(r.root.join("big.txt"), &big).unwrap();
    for (tool, input) in [
        ("write_file", json!({"path": "big.txt", "content": "b", "mode": "append"})),
        ("edit_file", json!({"path": "big.txt", "old": "aaaa", "new": "b"})),
    ] {
        let out = r.call(tool, input.clone()).await;
        assert!(out.is_error && out.content.contains("larger than"), "{tool}: {}", out.content);
    }
    assert_eq!(std::fs::metadata(r.root.join("big.txt")).unwrap().len(), big.len() as u64, "nothing was cut");
}

#[tokio::test]
async fn a_worker_reads_nothing_under_proc_sys_or_dev() {
    let r = rig();
    for path in ["/proc/self/environ", "/proc/1/cmdline", "/sys/class/net", "/dev/null"] {
        for tool in ["read_file", "list_dir"] {
            let out = r.call(tool, json!({"path": path})).await;
            assert!(out.is_error && out.content.contains("never reads"), "{tool} {path}: {}", out.content);
        }
    }
}
