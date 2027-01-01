//! Case G10: no change without a record of it on disk (config.md section 6), and a check that gives no answer refuses (tools.md).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{ToolCall, ToolCallStatus};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// Reads the audit log while it runs.
struct Looks(ToolContract, PathBuf);

#[async_trait]
impl Tool for Looks {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        Ok(ToolOutput::ok(std::fs::read_to_string(&self.1).unwrap_or_default()))
    }
}

/// Leaves a file where it ran; its check answers after so many seconds.
struct Marks(ToolContract, PathBuf, u64);

#[async_trait]
impl Tool for Marks {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn precheck(&self, _input: &Value, _ctx: &ToolContext) -> Option<String> {
        tokio::time::sleep(Duration::from_secs(self.2)).await;
        None
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        std::fs::write(&self.1, "ran").unwrap();
        Ok(ToolOutput::ok("ran"))
    }
}

fn reading() -> ToolContract {
    ToolContract::read_only("probe", "probe", json!({"type": "object", "properties": {"password": {"type": "string"}}}))
}

fn changing() -> ToolContract {
    reading().mutating(SideEffect::System, Risk::Medium)
}

async fn one(tool: Arc<dyn Tool>, audit: Arc<AuditLog>, dir: &Path) -> (String, ToolCallStatus) {
    let store = SessionStore::new(dir.join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, _) = broadcast::channel(64);
    let mut tools = ToolRegistry::new();
    tools.register(tool);
    let cfg = crate::common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: Some(audit),
        model: Arc::new(crate::common::ScriptedModel::new(vec![])),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(5)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let call = ToolCall { id: "c1".into(), name: "probe".into(), input: json!({"password": "made-up"}) };
    let (msg, status) = agent.execute_call(&session, "t1", &call, &CancellationToken::new(), PrivilegeMethod::None).await;
    (msg.content, status)
}

/// An audit log whose every append fails: a pipe whose reader has gone.
fn broken_audit(dir: &Path) -> Arc<AuditLog> {
    let pipe = dir.join("audit.jsonl");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let other = pipe.clone();
    let thread = std::thread::spawn(move || {
        drop(std::fs::OpenOptions::new().write(true).open(&other).unwrap());
        std::fs::File::open(&other).unwrap()
    });
    let audit = Arc::new(AuditLog::open(&pipe).unwrap());
    drop(thread.join().unwrap());
    assert!(audit.append(AuditKind::Start, "", json!({})).is_err(), "the log is broken");
    audit
}

fn records(log: &str) -> Vec<Value> {
    log.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[tokio::test]
async fn a_change_has_a_record_on_disk_before_it_runs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let audit = Arc::new(AuditLog::open(&path).unwrap());
    let (seen, _) = one(Arc::new(Looks(changing(), path.clone())), audit.clone(), dir.path()).await;
    let seen = records(&seen);
    assert_eq!(seen.len(), 1, "while it ran: {seen:?}");
    let (kind, data) = (&seen[0]["kind"], &seen[0]["data"]);
    assert_eq!((kind.as_str(), data["callId"].as_str(), data["turnId"].as_str(), data["tool"].as_str(), data["origin"].as_str()), (Some("toolStart"), Some("c1"), Some("t1"), Some("probe"), Some("chat")));
    assert_eq!(data["inputSha256"].as_str().map(str::len), Some(64));
    assert!(!seen[0].to_string().contains("made-up") && data["input"].as_str().unwrap().contains("redacted"), "{data}");
    let log = std::fs::read_to_string(&path).unwrap();
    let after = records(&log);
    assert_eq!(after.iter().map(|r| r["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["toolStart", "toolCall"], "the record at the end stays");
    kagent_core::audit::verify(&path).expect("one chain");
    // The control: a tool that only reads has the record at the end alone, as before.
    let (seen, _) = one(Arc::new(Looks(reading(), path.clone())), audit, dir.path()).await;
    assert_eq!(records(&seen).len(), 2, "nothing new while it ran: {seen}");
}

#[tokio::test]
async fn a_change_does_not_run_when_its_record_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("marker");
    let audit = broken_audit(dir.path());
    let (out, status) = one(Arc::new(Marks(changing(), marker.clone(), 0)), audit.clone(), dir.path()).await;
    assert!(!marker.exists(), "it ran with no record: {status:?} {out}");
    assert!(status == ToolCallStatus::Denied && out.contains("audit log") && out.contains("nothing was run"), "{status:?} {out}");
    // The control: a tool that only reads still answers.
    let (_, status) = one(Arc::new(Marks(reading(), marker.clone(), 0)), audit, dir.path()).await;
    assert!(status == ToolCallStatus::Ok && marker.exists(), "{status:?}");
}

/// In real time: the limit is the 20 seconds of the product.
#[tokio::test]
async fn a_precheck_that_times_out_does_not_let_the_call_through() {
    let (late, slow) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let run = |dir: PathBuf, secs: u64| async move {
        let marker = dir.join("marker");
        let audit = Arc::new(AuditLog::open(&dir.join("audit.jsonl")).unwrap());
        let (out, status) = one(Arc::new(Marks(changing(), marker.clone(), secs)), audit, &dir).await;
        (marker.exists(), out, status)
    };
    let ((ran, out, status), control) = tokio::join!(run(late.path().into(), 25), run(slow.path().into(), 2));
    assert!(!ran, "it ran although its check gave no answer: {status:?} {out}");
    assert!(status == ToolCallStatus::Denied && out.contains("gave no answer in 20 seconds"), "{status:?} {out}");
    assert!(control.0 && control.2 == ToolCallStatus::Ok, "the control: a slow check that answers in time: {control:?}");
}
