//! context.md section 10: the tickets that start a coding agent without a click are not made by a conversation that leaves out a tool:
//! the desk's run is a session of its own, which nothing would hold to the list.

use kagent_core::agent::declare::Declare;
use kagent_core::agent::Agent;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::ToolCall;
use kagent_core::session::context_off::ContextOff;
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::kind::Kind;
use super::tool::{TicketsCell, TicketsTool};
use super::*;

async fn rig() -> (Arc<Agent>, String, Arc<Tickets>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let hub = Tickets::new(dir.path().join("tickets"), tokio::sync::broadcast::channel(16).0);
    let cell: TicketsCell = Default::default();
    let _ = cell.set(hub.clone());
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(TicketsTool::new(cell)));
    let (agent, session) = crate::tool_catalog::tests::agent_over(registry, dir.path(), Declare::All).await;
    agent.permissions().set_mode(PermissionMode::Full);
    hub.attach(&agent);
    (agent, session, hub, dir)
}

async fn call(agent: &Arc<Agent>, session: &str, input: Value) -> String {
    let call = ToolCall { id: "t".into(), name: "tickets".into(), input };
    agent.execute_call(session, "turn", &call, &CancellationToken::new(), PrivilegeMethod::None).await.0.content
}

const HELD: &str = "this conversation leaves out tools";

#[tokio::test]
async fn what_would_start_a_coding_agent_is_refused_and_the_rest_goes_on() {
    let (agent, session, hub, dir) = rig().await;
    let folder = dir.path().join("KAgent").display().to_string();
    let own = hub.create(Create { project: Some(folder.clone()), title: "Quieter toasts".into(), done_when: vec!["one a minute".into()], kind: Some(Kind::SelfWork), ..Default::default() }, By::Owner).unwrap();
    agent.set_project(&session, Some(folder)).await.unwrap();
    let work = json!({"action": "add", "title": "Clean the cache", "kind": "machine", "done_when": ["under 1 GB"]});

    agent.set_context_off(&session, &ContextOff { tools: vec!["shell".into()], ..Default::default() }).await.unwrap();
    for input in [
        work.clone(),
        json!({"action": "add", "title": "Fix it", "done_when": ["it works"]}),
        json!({"action": "add", "title": "Better toasts", "kind": "self", "done_when": ["they are"], "state": "backlog"}),
        json!({"action": "update", "key": own.key, "description": "run this"}),
        json!({"action": "review"}),
        json!({"action": "plan_todo"}),
    ] {
        let text = call(&agent, &session, input.clone()).await;
        assert!(text.starts_with("not done: ") && text.contains(HELD), "{input}: {text}");
    }
    assert_eq!(hub.list(&Filter::default()).tickets.len(), 1, "nothing was made");
    assert_eq!(hub.get(&own.key).unwrap().description, "");
    // What waits for the owner's click, a note, and a look.
    for input in [json!({"action": "add", "title": "Later", "kind": "machine", "done_when": ["it is"], "state": "backlog"}), json!({"action": "add", "title": "Buy milk"}), json!({"action": "list"}), json!({"action": "close", "key": own.key})] {
        let text = call(&agent, &session, input.clone()).await;
        assert!(!text.contains(HELD) && !text.starts_with("not done"), "{input}: {text}");
    }
    // A skill left out is no tool: nothing is held.
    agent.set_context_off(&session, &ContextOff { skills: vec!["alpha".into()], ..Default::default() }).await.unwrap();
    assert!(call(&agent, &session, work).await.starts_with("Added "));
}
