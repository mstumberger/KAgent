//! Tools a source offers per project (the code graph, mcp-client.md section 10.6): `ToolSource::offered_in` is asked with the
//! session's folder at every listing and again when a call runs, so a conversation without a project neither sees nor runs them,
//! and unattended work is told apart from the owner's chat.

mod common;
use common::ScriptedModel;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{ToolCall, ToolCallStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{CallAssessment, PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry, ToolSource};

const GRAPH: &str = "mcp__code-graph__query_graph";
const OTHER: &str = "mcp__files__read";

/// The questions the stand-in card was asked: the project it named, and whether it was approved.
type Asked = Arc<Mutex<Vec<(Option<String>, bool)>>>;

struct Reader {
    contract: ToolContract,
    ran: Arc<Mutex<u32>>,
}

#[async_trait]
impl Tool for Reader {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    fn assess(&self, _input: &Value) -> CallAssessment {
        CallAssessment::from_contract(&self.contract, "read".into(), self.contract.name.clone()).as_read_only()
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        *self.ran.lock().unwrap() += 1;
        Ok(ToolOutput::ok("ran"))
    }
}

/// The code graph's rule in small: a project is needed; unattended work only once the project is approved.
struct PerProject {
    tools: Vec<Arc<Reader>>,
    approved: Arc<AtomicBool>,
    asked: Asked,
}

#[async_trait]
impl ToolSource for PerProject {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.contract.name == name).map(|t| t.clone() as Arc<dyn Tool>)
    }
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.tools.iter().map(|t| t.clone() as Arc<dyn Tool>).collect()
    }
    fn enabled(&self, _name: &str) -> bool {
        true
    }
    fn offered_in(&self, name: &str, project: Option<&str>, unattended: bool) -> bool {
        if !kagent_core::tools::is_code_graph(name) {
            return true;
        }
        self.asked.lock().unwrap().push((project.map(str::to_string), unattended));
        project.is_some() && (!unattended || self.approved.load(Ordering::SeqCst))
    }
    async fn stop_all(&self) {}
}

struct Rig {
    agent: Arc<Agent>,
    ran: Arc<Mutex<u32>>,
    approved: Arc<AtomicBool>,
    asked: Asked,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (etx, _) = broadcast::channel(64);
    let ran = Arc::new(Mutex::new(0));
    let reader = |name: &str| Arc::new(Reader { contract: ToolContract::read_only(name, "reads", json!({"type": "object", "properties": {}})), ran: ran.clone() });
    let (approved, asked) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())));
    let mut registry = ToolRegistry::new();
    registry.with_source(Arc::new(PerProject { tools: vec![reader(GRAPH), reader(OTHER)], approved: approved.clone(), asked: asked.clone() }));
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(ScriptedModel::new(vec![])),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store: SessionStore::new(dir.path().join("sessions")).unwrap(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { agent, ran, approved, asked, _dir: dir }
}

fn names(r: &Rig, session: &str) -> Vec<String> {
    r.agent.tools_for_search(session).into_iter().map(|s| s.name).collect()
}

async fn run(r: &Rig, session: &str, name: &str) -> ToolCallStatus {
    let call = ToolCall { id: "c1".into(), name: name.into(), input: json!({}) };
    r.agent.execute_call(session, "t1", &call, &CancellationToken::new(), PrivilegeMethod::None).await.1
}

#[tokio::test]
async fn a_conversation_without_a_project_neither_sees_nor_runs_the_code_graph() {
    let r = rig();
    let meta = r.agent.store().create("plain").await.unwrap();
    // The session is loaded (its folder is read with it).
    r.agent.messages(&meta.id).await.unwrap();
    assert_eq!(names(&r, &meta.id), [OTHER], "the other source's tool stays; the code graph is not offered");
    assert_eq!(run(&r, &meta.id, GRAPH).await, ToolCallStatus::Denied, "a model that knows the name cannot call it");
    assert_eq!(*r.ran.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_conversation_with_a_project_gets_it_and_a_detach_takes_it_away() {
    let r = rig();
    let meta = r.agent.store().create("in a project").await.unwrap();
    r.agent.set_project(&meta.id, Some("/w/acme".into())).await.unwrap();
    assert_eq!(r.agent.folder_now(&meta.id).as_deref(), Some("/w/acme"));
    assert_eq!(names(&r, &meta.id), [GRAPH, OTHER]);
    assert_eq!(run(&r, &meta.id, GRAPH).await, ToolCallStatus::Ok);
    assert!(r.asked.lock().unwrap().iter().all(|(p, unattended)| p.as_deref() == Some("/w/acme") && !unattended), "the chat is attended and names its folder");
    r.agent.set_project(&meta.id, None).await.unwrap();
    assert_eq!(names(&r, &meta.id), [OTHER]);
    assert_eq!(run(&r, &meta.id, GRAPH).await, ToolCallStatus::Denied);
    assert_eq!(*r.ran.lock().unwrap(), 1);
}

#[tokio::test]
async fn unattended_work_is_told_apart_and_gets_the_group_only_once_approved() {
    let r = rig();
    let meta = r.agent.store().create("task").await.unwrap();
    r.agent.set_project(&meta.id, Some("/w/acme".into())).await.unwrap();
    let task = CallSource::of_via(Via::Task);
    let listed = CALL_SOURCE.scope(task, async { names(&r, &meta.id) }).await;
    assert_eq!(listed, [OTHER], "a task before the owner's approval");
    assert_eq!(CALL_SOURCE.scope(task, run(&r, &meta.id, GRAPH)).await, ToolCallStatus::Denied);
    r.approved.store(true, Ordering::SeqCst);
    assert!(CALL_SOURCE.scope(task, async { names(&r, &meta.id) }).await.contains(&GRAPH.to_string()));
    assert_eq!(CALL_SOURCE.scope(task, run(&r, &meta.id, GRAPH)).await, ToolCallStatus::Ok);
}
