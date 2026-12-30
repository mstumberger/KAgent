//! What a conversation leaves out goes with the task it makes (context.md section 10, automations.md section 1), through the real tool,
//! the real store and the real agent on a scripted model that tries what is left out.

use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Role, ToolCall, ToolCallStatus};
use kagent_core::session::context_off::ContextOff;
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use serde_json::Value;
use tokio::sync::mpsc;

use super::*;
use crate::tasks::tools::TasksTool;

/// Says that it ran.
struct Probe(ToolContract, Arc<AtomicUsize>);

#[async_trait]
impl Tool for Probe {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _: Value, _: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("ran"))
    }
}

/// In every turn: `web_fetch` and the skill `alpha`, then the end. Keeps the names declared in the first request of each turn.
struct Tries(Arc<Mutex<Vec<Vec<String>>>>);

#[async_trait]
impl ModelClient for Tries {
    async fn complete(&self, r: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, _: CancellationToken) -> anyhow::Result<ModelResponse> {
        if r.messages.last().is_some_and(|m| m.role == Role::Tool) {
            let _ = deltas.send(ModelDelta::Text("done".into()));
            return Ok(ModelResponse { text: "done".into(), ..Default::default() });
        }
        self.0.lock().unwrap().push(r.tools.iter().map(|t| t.name.clone()).collect());
        let call = |id: &str, name: &str, input: Value| ToolCall { id: id.into(), name: name.into(), input };
        Ok(ModelResponse { tool_calls: vec![call("c1", "web_fetch", json!({})), call("c2", "load_skill", json!({"name": "alpha"}))], ..Default::default() })
    }
}

struct Daemon {
    agent: Arc<Agent>,
    store: Arc<TaskStore>,
    runner: Runner,
    ran: Arc<AtomicUsize>,
    declared: Arc<Mutex<Vec<Vec<String>>>>,
}

/// A daemon over the files of `dir`: a second one is the same daemon after a restart.
fn daemon(dir: &std::path::Path) -> Daemon {
    let (events, _) = broadcast::channel(1024);
    let (ran, declared) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
    std::fs::create_dir_all(dir.join("tasks")).unwrap();
    let store = TaskStore::load(&dir.join("tasks"), events.clone(), TasksSection::default());
    let mut tools = ToolRegistry::new();
    for name in ["web_fetch", "load_skill"] {
        let schema = json!({"type": "object", "properties": {"name": {"type": "string"}}});
        tools.register(Arc::new(Probe(ToolContract::read_only(name, "a probe", schema), ran.clone())));
    }
    tools.register(Arc::new(TasksTool::with_clock(store.clone(), Arc::new(now))));
    let cfg = AgentConfig { model_ref: "fake::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 6, options: Default::default(), privilege: Default::default(), context_tokens: 200_000, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(Tries(declared.clone())),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(dir.join("sessions")).unwrap(),
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let runner = Runner { store: store.clone(), runner: Arc::new(AgentRunner { agent: agent.clone(), runs: None, keeper: None, events }), deliver: Arc::new(Recorder::default()), now: Arc::new(now), checks: None, workflows: None, self_job: None };
    Daemon { agent, store, runner, ran, declared }
}

impl Daemon {
    async fn tool(&self, session: &str, input: Value) -> String {
        let call = ToolCall { id: "t".into(), name: "tasks".into(), input };
        let (message, status) = self.agent.execute_call(session, "turn", &call, &CancellationToken::new(), PrivilegeMethod::None).await;
        assert_eq!(status, ToolCallStatus::Ok, "{}", message.content);
        message.content
    }

    /// Run `task` now and give back its session.
    async fn run(&self, task: &str) -> String {
        self.store.request_run(task).unwrap();
        let claimed = self.store.claim(now(), 2).remove(0);
        tokio::time::timeout(Duration::from_secs(20), self.runner.run(&claimed, LONG)).await.expect("the run ends");
        self.store.get(task).unwrap().last_session.expect("the run had a session")
    }

    async fn refused(&self, session: &str) -> bool {
        let messages = self.agent.messages(session).await.unwrap();
        let mut told = messages.iter().filter(|m| m.role == Role::Tool).peekable();
        told.peek().is_some() && told.all(|m| m.content.starts_with("This tool is left out of this conversation by the owner."))
    }
}

fn off() -> ContextOff {
    ContextOff { tool_groups: vec!["web".into()], skills: vec!["alpha".into()], memories: vec!["vault".into()], ..Default::default() }
}

#[tokio::test]
async fn a_task_a_conversation_made_is_held_to_what_the_conversation_leaves_out() {
    let dir = tempfile::tempdir().unwrap();
    let d = daemon(dir.path());
    let chat = d.agent.store().create("chat").await.unwrap().id;
    d.agent.set_context_off(&chat, &off()).await.unwrap();
    // The model asks for the list to be empty: the field is not one of the tool's.
    let sneaky = ToolCall { id: "s".into(), name: "tasks".into(), input: json!({"action": "add", "what": "x", "contextOff": {}}) };
    let (_, status) = d.agent.execute_call(&chat, "turn", &sneaky, &CancellationToken::new(), PrivilegeMethod::None).await;
    assert_eq!(status, ToolCallStatus::Error);
    d.tool(&chat, json!({"action": "add", "what": "fetch the page and load alpha", "kind": "agent"})).await;
    let task = d.store.list()[0].clone();
    // The detail the window reads shows it.
    assert_eq!(TaskStore::view(&task)["contextOff"], json!({"toolGroups": ["web"], "skills": ["alpha"], "memories": ["vault"]}));

    // A run the model asks for itself.
    d.tool(&chat, json!({"action": "run", "id": task.id})).await;
    let session = d.run(&task.id).await;
    assert_ne!(session, chat);
    assert!(d.refused(&session).await, "{:?}", d.agent.messages(&session).await.unwrap());
    assert_eq!(d.agent.store().meta(&session).await.unwrap().context_off, Some(off()), "the memories too, which only the recall reads");
    assert_eq!(d.declared.lock().unwrap().last().unwrap(), &["load_skill", "tasks"], "not declared either");

    // After a restart, and with the conversation put back or gone: it is the task's now.
    d.agent.set_context_off(&chat, &ContextOff::default()).await.unwrap();
    let d = daemon(dir.path());
    let session = d.run(&task.id).await;
    assert!(d.refused(&session).await, "after a restart");
    assert_eq!(d.ran.load(Ordering::SeqCst), 0, "nothing of it ran");
}

#[tokio::test]
async fn a_change_from_a_conversation_adds_its_list_and_the_owners_own_task_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let d = daemon(dir.path());
    // The owner's task, made in the window, with one session for all runs.
    let task = d.store.add(TaskInput::parse(json!({"what": "look", "kind": "agent", "session": "reuse"})).unwrap(), now()).unwrap();
    assert_eq!(TaskStore::view(&task).get("contextOff"), None);
    let session = d.run(&task.id).await;
    assert_eq!(d.ran.load(Ordering::SeqCst), 2, "both ran");

    let chat = d.agent.store().create("chat").await.unwrap().id;
    d.agent.set_context_off(&chat, &off()).await.unwrap();
    // Asked for by the conversation, it is still the owner's task.
    d.tool(&chat, json!({"action": "pause", "id": task.id})).await;
    d.tool(&chat, json!({"action": "resume", "id": task.id})).await;
    assert_eq!(TaskStore::view(&d.store.get(&task.id).unwrap()).get("contextOff"), None);
    // Changed by it, the task has its list, also in the session it already has.
    d.tool(&chat, json!({"action": "update", "id": task.id, "what": "fetch the page"})).await;
    d.ran.store(0, Ordering::SeqCst);
    assert_eq!(d.run(&task.id).await, session, "the same session");
    assert_eq!(d.ran.load(Ordering::SeqCst), 0, "held in the session it had");

    // Another conversation adds to the list and takes nothing from it; the owner's change in the window leaves it.
    let other = d.agent.store().create("other").await.unwrap().id;
    d.agent.set_context_off(&other, &ContextOff { tools: vec!["shell".into()], ..Default::default() }).await.unwrap();
    d.tool(&other, json!({"action": "update", "id": task.id, "title": "Look"})).await;
    d.store.update(&task.id, json!({"title": "Look again"}), now()).unwrap();
    assert_eq!(TaskStore::view(&d.store.get(&task.id).unwrap())["contextOff"], json!({"toolGroups": ["web"], "tools": ["shell"], "skills": ["alpha"], "memories": ["vault"]}));
}

/// A reminder runs no tool, but a later change can make it an agent task: it keeps the list it was made under.
#[tokio::test]
async fn a_reminder_turned_into_an_agent_task_is_held_too() {
    let dir = tempfile::tempdir().unwrap();
    let d = daemon(dir.path());
    let chat = d.agent.store().create("chat").await.unwrap().id;
    d.agent.set_context_off(&chat, &off()).await.unwrap();
    d.tool(&chat, json!({"action": "add", "what": "stretch", "kind": "remind"})).await;
    let task = d.store.list()[0].id.clone();
    d.store.update(&task, json!({"kind": "agent"}), now()).unwrap();
    let session = d.run(&task).await;
    assert!(d.refused(&session).await);
}
