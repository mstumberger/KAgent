//! The code graph against a fake `uv` (`fixtures/fake_uv.py`, python3 stdlib, on a test `PATH`): nothing is installed, nothing
//! reaches the network. The rig answers the card with a fake asker.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::query::Caller;
use super::setup::{CodeGraphSection, REQUIREMENTS, SERVER};
use super::{Asker, CodeGraph, Deps, Limits};
use crate::mcp_client::proto::CallOutput;

pub(crate) const FAKE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/code_graph/fixtures/fake_uv.py");

pub(crate) struct FakeAsker {
    pub asked: Mutex<Vec<String>>,
    pub yes: AtomicBool,
}

#[async_trait]
impl Asker for FakeAsker {
    async fn ask(&self, _session_id: &str, folder: &str, _cancel: &CancellationToken) -> bool {
        self.asked.lock().unwrap().push(folder.to_string());
        self.yes.load(Ordering::SeqCst)
    }
}

pub(crate) struct Rig {
    pub _dir: tempfile::TempDir,
    pub root: PathBuf,
    pub graph: Arc<CodeGraph>,
    pub checkout: PathBuf,
    pub section: Arc<Mutex<CodeGraphSection>>,
    pub asker: Arc<FakeAsker>,
    pub events: broadcast::Sender<kagent_core::protocol::AgentEvent>,
}

pub(crate) fn fast() -> Limits {
    Limits { init: Duration::from_secs(10), call: Duration::from_secs(10), build: Duration::from_secs(10), scan_gap: Duration::ZERO, ready_ttl: Duration::ZERO, ..Limits::default() }
}

/// A rig whose daemon has `extra` in its environment; with `uv`, the fake is on its `PATH`.
pub(crate) fn rig_full(with_uv: bool, extra: Vec<(String, String)>, limits: Limits) -> Rig {
    rig_inner(with_uv, extra, limits, true)
}

/// A rig whose card is the agent's (`attach`), not the fake's.
pub(crate) fn rig_for_agent() -> Rig {
    rig_inner(true, vec![], fast(), false)
}

fn rig_inner(with_uv: bool, extra: Vec<(String, String)>, limits: Limits, fake_card: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let checkout = root.join("tools/coograph");
    std::fs::create_dir_all(checkout.join(".github/code-graph")).unwrap();
    std::fs::write(checkout.join(SERVER), "# not run: the fake uv answers\n").unwrap();
    std::fs::write(checkout.join(REQUIREMENTS), "mcp\n").unwrap();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    if with_uv {
        std::fs::copy(FAKE, bin.join("uv")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join("uv"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // python3 for the fake's first line is found through the rest of the real PATH.
    let mut env = vec![("PATH".to_string(), format!("{}:/usr/local/bin:/usr/bin:/bin", bin.display())), ("HOME".to_string(), root.display().to_string())];
    env.extend(extra);
    let section = Arc::new(Mutex::new(CodeGraphSection { enabled: true, checkout: checkout.display().to_string(), allow_links: vec![] }));
    let (events, _) = broadcast::channel(64);
    let read = section.clone();
    let graph = CodeGraph::new(Deps {
        settings: Arc::new(move || read.lock().unwrap().clone()),
        data_dir: root.join("data"),
        log_dir: root.join("data/mcp-logs"),
        daemon_env: env,
        systemd_run: None,
        events: events.clone(),
        redact: Some(Arc::new(|t: &str| t.replace("tok-SECRET", "<redacted>"))),
        own_dirs: (root.join("config"), root.join("data")),
        limits,
    });
    let asker = Arc::new(FakeAsker { asked: Mutex::new(Vec::new()), yes: AtomicBool::new(true) });
    if fake_card {
        graph.set_asker(asker.clone());
    }
    Rig { _dir: dir, root, graph, checkout, section, asker, events }
}

pub(crate) fn rig() -> Rig {
    rig_full(true, vec![], fast())
}

impl Rig {
    /// A git project under the rig's folder: its canonical path as a conversation stores it.
    pub fn project(&self, name: &str) -> String {
        let p = self.root.join("projects").join(name);
        std::fs::create_dir_all(p.join(".git/info")).unwrap();
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(p.join("src/lib.rs"), "pub fn a() { b() }\nfn b() {}\n").unwrap();
        p.display().to_string()
    }

    pub async fn ask(&self, project: Option<&str>, tool: &str, unattended: bool) -> Result<CallOutput, String> {
        let cancel = CancellationToken::new();
        self.graph.query(Caller { session_id: "s1", project, unattended, cancel: &cancel }, tool, json!({"pattern": "callers_of", "node_name": "b"})).await
    }

    fn lines(&self, file: &str) -> Vec<Value> {
        std::fs::read_to_string(self.checkout.join(file)).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    pub fn starts(&self) -> Vec<Value> {
        self.lines("starts.jsonl")
    }

    /// The tools the server was called with, in order.
    pub fn calls(&self) -> Vec<String> {
        self.lines("calls.jsonl").iter().map(|c| c["tool"].as_str().unwrap().to_string()).collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // No fake server outlives its test.
        for (_, pid) in self.graph.running() {
            kagent_core::tools::exec::kill_group(pid, "KILL");
        }
    }
}

#[tokio::test]
async fn the_command_line_is_the_fixed_parts_and_the_checked_paths_and_the_folder_is_the_project() {
    let r = rig();
    let p = r.project("acme");
    let out = r.ask(Some(&p), "query_graph", false).await.unwrap();
    assert!(out.text.contains("\"cwd\""), "{}", out.text);
    let starts = r.starts();
    assert_eq!(starts.len(), 1);
    let argv: Vec<&str> = starts[0]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let (req, server) = (r.checkout.join(REQUIREMENTS).display().to_string(), r.checkout.join(SERVER).display().to_string());
    assert_eq!(argv, ["run", "-p", ">=3.10", "--with-requirements", req.as_str(), server.as_str()], "after the found uv itself");
    assert_eq!(starts[0]["cwd"], json!(p));
}

#[tokio::test]
async fn off_an_invalid_checkout_and_a_missing_uv_offer_nothing_and_start_nothing() {
    let r = rig();
    let p = r.project("acme");
    assert!(r.graph.offered(Some(&p), false));
    r.section.lock().unwrap().enabled = false;
    assert!(!r.graph.offered(Some(&p), false));
    assert!(r.ask(Some(&p), "query_graph", false).await.unwrap_err().contains("not available (off)"));
    r.section.lock().unwrap().enabled = true;
    std::fs::remove_file(r.checkout.join(SERVER)).unwrap();
    assert!(!r.graph.offered(Some(&p), false));
    assert!(r.ask(Some(&p), "query_graph", false).await.unwrap_err().contains("checkout not valid"));
    let no_uv = rig_full(false, vec![], fast());
    let q = no_uv.project("acme");
    assert!(!no_uv.graph.offered(Some(&q), false));
    assert!(no_uv.ask(Some(&q), "query_graph", false).await.unwrap_err().contains("uv not found"));
    assert_eq!(no_uv.graph.view()["uv"], Value::Null);
    assert!(r.starts().is_empty() && no_uv.starts().is_empty() && r.asker.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn one_process_per_project_shared_by_its_conversations_and_none_without_a_project() {
    let r = rig();
    let (a, b) = (r.project("acme"), r.project("beta"));
    r.ask(Some(&a), "query_graph", false).await.unwrap();
    r.ask(Some(&a), "graph_stats", false).await.unwrap();
    // A second conversation of the same project: the same process.
    let cancel = CancellationToken::new();
    r.graph.query(Caller { session_id: "s2", project: Some(&a), unattended: false, cancel: &cancel }, "get_minimal_context", json!({"task": "x"})).await.unwrap();
    r.ask(Some(&b), "query_graph", false).await.unwrap();
    let starts = r.starts();
    assert_eq!(starts.len(), 2, "one start per project: {starts:?}");
    assert_eq!((starts[0]["cwd"].as_str(), starts[1]["cwd"].as_str()), (Some(a.as_str()), Some(b.as_str())));
    assert_eq!(r.graph.running().len(), 2);
    assert!(!r.graph.offered(None, false));
    assert!(r.ask(None, "query_graph", false).await.unwrap_err().contains("no project folder"));
    assert_eq!(r.starts().len(), 2);
}

#[tokio::test]
async fn the_childs_environment_holds_no_token_and_no_key_of_the_daemon() {
    let secrets = vec![("KAGENT_TOKEN".to_string(), "tok-SECRET".to_string()), ("ANTHROPIC_API_KEY".to_string(), "sk-ant-x".to_string()), ("GEMINI_API_KEY".to_string(), "g-x".to_string()), ("AWS_SECRET_ACCESS_KEY".to_string(), "aws-x".to_string())];
    let r = rig_full(true, secrets, fast());
    let p = r.project("acme");
    r.ask(Some(&p), "graph_stats", false).await.unwrap();
    let env = r.starts()[0]["env"].as_object().unwrap().clone();
    for name in ["KAGENT_TOKEN", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "AWS_SECRET_ACCESS_KEY"] {
        assert!(!env.contains_key(name), "{name} reached the server");
    }
    let all = serde_json::to_string(&env).unwrap();
    assert!(!all.contains("tok-SECRET") && !all.contains("sk-ant-x"));
    assert!(env.contains_key("PATH") && env.contains_key("HOME"), "the short allow list");
}

#[tokio::test]
async fn a_maintenance_tool_or_an_unknown_name_is_never_run_for_a_model() {
    let r = rig();
    let p = r.project("acme");
    for tool in ["build_graph", "update_graph", "visualize_graph", "rm_everything"] {
        assert!(r.ask(Some(&p), tool, false).await.unwrap_err().contains("not a tool of the code graph a model may call"), "{tool}");
    }
    assert!(r.starts().is_empty() && r.calls().is_empty());
}

#[tokio::test]
async fn the_idle_server_is_ended_and_starts_again_at_the_next_call() {
    let r = rig();
    let p = r.project("acme");
    r.ask(Some(&p), "graph_stats", false).await.unwrap();
    let pid = r.graph.running()[0].1;
    assert_eq!(r.graph.reap(std::time::Instant::now()).await, 0, "used just now");
    let later = std::time::Instant::now() + r.graph.deps.limits.idle;
    assert_eq!(r.graph.reap(later).await, 1);
    assert!(r.graph.running().is_empty());
    for _ in 0..100 {
        if !kagent_core::tools::exec::group_alive(pid) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!kagent_core::tools::exec::group_alive(pid), "the process group is gone");
    r.ask(Some(&p), "graph_stats", false).await.unwrap();
    assert_eq!(r.starts().len(), 2);
}

#[tokio::test]
async fn the_kill_switch_ends_every_server() {
    let r = rig();
    let (a, b) = (r.project("acme"), r.project("beta"));
    r.ask(Some(&a), "graph_stats", false).await.unwrap();
    r.ask(Some(&b), "graph_stats", false).await.unwrap();
    r.graph.stop_all().await;
    assert!(r.graph.running().is_empty());
}

#[tokio::test]
async fn a_result_is_redacted() {
    let r = rig();
    let p = r.project("acme");
    let cancel = CancellationToken::new();
    let out = r.graph.query(Caller { session_id: "s1", project: Some(&p), unattended: false, cancel: &cancel }, "get_minimal_context", json!({"task": "find tok-SECRET"})).await.unwrap();
    assert!(!out.text.contains("tok-SECRET") && out.text.contains("<redacted>"), "{}", out.text);
}
