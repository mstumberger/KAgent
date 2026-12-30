//! context.md section 10: what is left out is not declared, and a call of it is not run.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::{LeftOutError, LEFT_OUT};
use crate::agent::recalled::{self, Recall, RecalledMemory};
use crate::agent::children::{ChildRequest, Profile};
use crate::agent::{Agent, AgentConfig, AgentDeps, SendOutcome};
use crate::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use crate::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use crate::protocol::{Message, ToolCall, ToolCallStatus, Usage, Via};
use crate::session::context_off::ContextOff;
use crate::session::{SessionOrigin, SessionStore};
use crate::tool::{PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry, ToolSource};

type Ran = Arc<Mutex<Vec<String>>>;
type Requests = Arc<Mutex<Vec<Vec<Message>>>>;

/// A tool that records that it ran.
struct Recorder(ToolContract, Ran);

#[async_trait]
impl Tool for Recorder {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.lock().unwrap().push(self.0.name.clone());
        Ok(ToolOutput::ok("ran"))
    }
}

fn tool(name: &str, ran: &Ran) -> Arc<dyn Tool> {
    Arc::new(Recorder(ToolContract::read_only(name, "d", json!({"type": "object", "properties": {"name": {"type": "string"}}})), ran.clone()))
}

/// The MCP server `docs`, with one tool.
struct Docs(Arc<dyn Tool>);

#[async_trait]
impl ToolSource for Docs {
    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        (name == self.0.contract().name).then(|| self.0.clone())
    }
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![self.0.clone()]
    }
    fn enabled(&self, _name: &str) -> bool {
        true
    }
    async fn stop_all(&self) {}
}

/// Answers "hi" with a counted prompt; on the word "hold" it waits for the cancel. Keeps the messages of every request.
struct Model(Requests);

#[async_trait]
impl ModelClient for Model {
    async fn complete(&self, r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.0.lock().unwrap().push(r.messages.clone());
        if r.messages.iter().rev().any(|m| m.content == "hold") {
            cancel.cancelled().await;
            anyhow::bail!("cancelled");
        }
        Ok(ModelResponse { text: "hi".into(), usage: Usage { input_tokens: 500, ..Default::default() }, ..Default::default() })
    }
}

const NAMES: [&str; 7] = ["web_fetch", "read_file", "shell", "load_skill", "todo_write", "ask_owner", "agent_run"];
const MCP: &str = "mcp__docs__search";

pub(super) struct Rig {
    pub(super) agent: Arc<Agent>,
    pub(super) session: String,
    pub(super) ran: Ran,
    pub(super) requests: Requests,
    pub(super) dir: tempfile::TempDir,
}

pub(super) fn agent_over(dir: &std::path::Path, ran: &Ran, requests: &Requests) -> Arc<Agent> {
    let mut registry = ToolRegistry::new();
    for name in NAMES {
        registry.register(tool(name, ran));
    }
    registry.with_source(Arc::new(Docs(tool(MCP, ran))));
    let (events, _) = broadcast::channel(256);
    let cfg = AgentConfig { model_ref: "fake::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: PrivilegeMethod::None, context_tokens: 200_000, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(Model(requests.clone())),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(1)),
        store: SessionStore::new(dir).unwrap(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    })
}

pub(super) async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (ran, requests) = (Ran::default(), Requests::default());
    let agent = agent_over(dir.path(), &ran, &requests);
    let session = agent.store().create("t").await.unwrap().id;
    Rig { agent, session, ran, requests, dir }
}

pub(super) fn off() -> ContextOff {
    ContextOff { tool_groups: vec!["web".into()], mcp_servers: vec!["docs".into()], tools: vec!["shell".into()], skills: vec!["alpha".into()], ..Default::default() }
}

pub(super) fn declared(agent: &Agent, session: &str) -> Vec<String> {
    let mut names: Vec<String> = agent.request_tools(session, "", 200_000).into_iter().map(|s| s.name).collect();
    names.sort();
    names
}

pub(super) async fn call(agent: &Arc<Agent>, session: &str, turn: &str, name: &str, input: Value) -> (String, ToolCallStatus) {
    let call = ToolCall { id: format!("c-{name}-{turn}"), name: name.into(), input };
    let (msg, status) = agent.execute_call(session, turn, &call, &CancellationToken::new(), PrivilegeMethod::None).await;
    (msg.content, status)
}

#[tokio::test]
async fn a_group_a_server_and_a_tool_are_not_declared_and_the_kept_set_starts_again() {
    let r = rig().await;
    r.agent.messages(&r.session).await.unwrap();
    let all = declared(&r.agent, &r.session);
    assert_eq!(all.len(), NAMES.len() + 1);
    r.agent.keep_declared(&r.session, &r.agent.request_tools(&r.session, "", 200_000), 200_000);
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    assert!(r.agent.kept_tools(&r.session).is_empty(), "the kept declared set starts again");
    assert_eq!(declared(&r.agent, &r.session), ["agent_run", "ask_owner", "load_skill", "read_file", "todo_write"]);
    assert_eq!(r.agent.tools_for_search(&r.session).len(), 5, "tool_search does not find them");
    let other = r.agent.store().create("o").await.unwrap().id;
    assert_eq!(declared(&r.agent, &other), all, "another conversation keeps everything");
    r.agent.set_context_off(&r.session, &ContextOff::default()).await.unwrap();
    assert_eq!(declared(&r.agent, &r.session), all, "put back");
    assert_eq!(r.agent.store().meta(&r.session).await.unwrap().context_off, None);
}

#[tokio::test]
async fn a_call_of_what_is_left_out_is_not_run_and_asks_nothing() {
    let r = rig().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    for (turn, name) in [("t1", "web_fetch"), ("t2", MCP), ("t3", "shell"), ("live", "shell")] {
        let got = call(&r.agent, &r.session, turn, name, json!({})).await;
        assert_eq!(got, (LEFT_OUT.to_string(), ToolCallStatus::Denied), "{name}");
    }
    let got = call(&r.agent, &r.session, "t4", "load_skill", json!({"name": " alpha "})).await;
    assert_eq!(got, (LEFT_OUT.to_string(), ToolCallStatus::Denied), "the skill");
    let spoken = ToolCall { id: "v".into(), name: "shell".into(), input: json!({}) };
    assert!(!r.agent.voice_gate(&r.session, &spoken).unwrap().1, "nothing is asked out loud");
    assert!(r.ran.lock().unwrap().is_empty(), "nothing ran: {:?}", r.ran.lock().unwrap());
    // What is not left out runs.
    assert_eq!(call(&r.agent, &r.session, "t5", "load_skill", json!({"name": "beta"})).await.1, ToolCallStatus::Ok);
    assert_eq!(call(&r.agent, &r.session, "t6", "read_file", json!({})).await.1, ToolCallStatus::Ok);
    assert_eq!(*r.ran.lock().unwrap(), ["load_skill", "read_file"]);
}

#[tokio::test]
async fn it_holds_after_a_restart_and_for_a_subagent() {
    let r = rig().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    // A new daemon over the same files, asked for the child first: its parent is read from the files.
    let agent = agent_over(r.dir.path(), &r.ran, &r.requests);
    let child = agent.store().create_with("job", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id;
    assert_eq!(call(&agent, &child, "t1", "web_fetch", json!({})).await.0, LEFT_OUT);
    assert_eq!(call(&agent, &child, "t2", "load_skill", json!({"name": "alpha"})).await.0, LEFT_OUT);
    assert!(!declared(&agent, &child).contains(&"shell".to_string()));
    assert_eq!(call(&agent, &r.session, "t3", "shell", json!({})).await.0, LEFT_OUT);
    assert!(r.ran.lock().unwrap().is_empty());
    assert_eq!(agent.store().meta(&child).await.unwrap().context_off, None, "nothing is copied into the child");
    // Put back in the parent: the child is free again.
    agent.set_context_off(&r.session, &ContextOff::default()).await.unwrap();
    assert_eq!(call(&agent, &child, "t4", "web_fetch", json!({})).await.1, ToolCallStatus::Ok);
}

#[tokio::test]
async fn what_the_loop_needs_is_refused_and_so_is_a_change_during_a_turn() {
    let r = rig().await;
    for off in [ContextOff { tools: vec!["ask_owner".into()], ..Default::default() }, ContextOff { tool_groups: vec!["agent".into()], ..Default::default() }] {
        assert!(matches!(r.agent.set_context_off(&r.session, &off).await, Err(LeftOutError::Protected(_))), "{off:?}");
    }
    let SendOutcome::Started { handle, .. } = r.agent.send(&r.session, "hold".into(), Via::Text).await.unwrap() else { panic!("idle") };
    assert!(matches!(r.agent.set_context_off(&r.session, &off()).await, Err(LeftOutError::Running)));
    assert_eq!(r.agent.store().meta(&r.session).await.unwrap().context_off, None);
    r.agent.cancel(&r.session).await;
    handle.wait().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
}

#[tokio::test]
async fn a_change_drops_the_kept_view() {
    let r = rig().await;
    let SendOutcome::Started { handle, .. } = r.agent.send(&r.session, "q".into(), Via::Text).await.unwrap() else { panic!("idle") };
    handle.wait().await;
    let before = r.agent.context_usage(&r.session).await.unwrap();
    assert!(before.measured);
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    let after = r.agent.context_usage(&r.session).await.unwrap();
    assert!(!after.measured && after.tools < before.tools, "an estimate of the next request: {after:?}");
}

#[tokio::test]
async fn a_subagent_still_starts_and_holds_what_its_parent_leaves_out() {
    let r = rig().await;
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    let request = ChildRequest { parent: r.session.clone(), description: "job".into(), prompt: "look".into(), profile: Profile::general(), model: None, worker: false, no_digest: true, strong: None };
    let child = r.agent.start_child(request).await.unwrap().id;
    r.agent.wait_idle(&child).await;
    assert_eq!(call(&r.agent, &child, "t", "shell", json!({})).await.0, LEFT_OUT);
    assert!(r.ran.lock().unwrap().is_empty());
}

/// Recalls the printer and the vault before every turn; the vault's body can change.
struct Memories(Arc<Mutex<String>>);

impl Recall for Memories {
    fn take(&self, _: &str) -> Vec<RecalledMemory> {
        let m = |name: &str, body: &str| RecalledMemory { name: name.into(), body: body.into() };
        vec![m("printer", "in the hallway"), m("vault", &self.0.lock().unwrap())]
    }
    fn allowed(&self, _: &str, _: &str) -> bool {
        true
    }
}

fn without(names: &[&str]) -> ContextOff {
    ContextOff { memories: names.iter().map(|n| n.to_string()).collect(), ..Default::default() }
}

async fn say(r: &Rig, text: &str) -> String {
    let SendOutcome::Started { handle, .. } = r.agent.send(&r.session, text.into(), Via::Text).await.unwrap() else { panic!("idle") };
    handle.wait().await;
    r.requests.lock().unwrap().last().unwrap().iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n")
}

async fn notes(r: &Rig) -> Vec<Message> {
    r.agent.messages(&r.session).await.unwrap().into_iter().filter(recalled::is_recalled_note).collect()
}

#[tokio::test]
async fn a_memory_left_out_leaves_the_request_and_is_not_recalled_again_while_the_stored_note_stays() {
    let r = rig().await;
    let vault = Arc::new(Mutex::new("zebrahollow".to_string()));
    r.agent.set_recall(Arc::new(Memories(vault.clone())));
    let sent = say(&r, "one").await;
    assert!(sent.contains("zebrahollow") && sent.contains("in the hallway"), "{sent}");
    let stored = serde_json::to_string(&notes(&r).await).unwrap();

    r.agent.set_context_off(&r.session, &without(&["vault"])).await.unwrap();
    // The view's estimate, before any further turn.
    let (_, detail) = r.agent.context_with_detail(&r.session).await.unwrap();
    let listed = serde_json::to_string(&detail).unwrap();
    assert!(listed.contains("printer") && !listed.contains(r#""label":"vault","chars""#), "{listed}");

    *vault.lock().unwrap() = "a new combination".into();
    let sent = say(&r, "two").await;
    assert!(sent.contains("in the hallway") && !sent.contains("zebrahollow") && !sent.contains("new combination"), "{sent}");
    assert_eq!(serde_json::to_string(&notes(&r).await).unwrap(), stored, "the stored note is byte for byte what it was, and there is no new one");

    // Not hidden from the model, so not refused: the memory tools still answer for it (context.md section 10).
    assert_eq!(r.agent.left_out_refusal(&r.session, "memory_get", &json!({"name": "vault"})), None);

    r.agent.set_context_off(&r.session, &ContextOff::default()).await.unwrap();
    let sent = say(&r, "three").await;
    assert!(sent.contains("zebrahollow") && sent.contains("new combination"), "put back: {sent}");
}

#[tokio::test]
async fn a_note_with_only_left_out_memories_is_not_sent_also_to_a_subagent() {
    let r = rig().await;
    r.agent.set_recall(Arc::new(Memories(Arc::new(Mutex::new("zebrahollow".into())))));
    r.agent.set_context_off(&r.session, &without(&["printer", "vault"])).await.unwrap();
    let sent = say(&r, "one").await;
    assert!(!sent.contains("Recalled memories") && notes(&r).await.is_empty(), "{sent}");
    let child = r.agent.store().create_with("job", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id;
    r.agent.messages(&child).await.unwrap();
    assert!(r.agent.left_out(&child).hides_memory("vault"));
}

/// The detail of the view as the card reads it: what is left out is listed, what can be left out says so.
#[tokio::test]
async fn the_detail_says_what_can_be_left_out_and_what_is() {
    let r = rig().await;
    let detail = |agent: Arc<Agent>, id: String| async move { serde_json::to_value(agent.context_with_detail(&id).await.unwrap().1).unwrap() };
    let before = detail(r.agent.clone(), r.session.clone()).await;
    assert_eq!(before["notSent"]["leftOut"], Value::Null);
    assert!(before.to_string().contains(r#""leave":{"kind":"mcpServer","name":"docs"}"#), "{before}");
    r.agent.set_context_off(&r.session, &off()).await.unwrap();
    let after = detail(r.agent.clone(), r.session.clone()).await;
    let listed: Vec<&str> = after["notSent"]["leftOut"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(listed, ["web", "docs", "shell", "alpha"]);
    assert!(!after.to_string().contains(r#""kind":"mcpServer","name":"docs"}}"#) && !after.to_string().contains(r#""leave":{"kind":"mcpServer""#), "{after}");
    // A child is held to it, but it is not the child's to put back.
    let child = r.agent.store().create_with("job", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id;
    assert_eq!(detail(r.agent.clone(), child).await["notSent"]["leftOut"], Value::Null);
}
