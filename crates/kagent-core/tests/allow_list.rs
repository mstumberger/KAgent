//! U3 (allow-list.md): a shell call that matches an entry runs without a card from the owner's chat, by the entry's own
//! program, and its audit record names the entry; a task's session, Telegram and an outside agent are not the list's
//! places; the card's Always makes the narrowest entry on a click only. Real `shell` tool, temporary folders.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::allowlist::{check_entry, AllowSink, EntryInput, Pattern};
use kagent_core::audit::AuditLog;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{PrivilegeMethod, ToolRegistry};

/// The daemon's side, recorded.
#[derive(Default)]
struct Sink {
    used: Mutex<Vec<String>>,
    remembered: Mutex<Vec<String>>,
}

impl AllowSink for Sink {
    fn used(&self, id: &str) {
        self.used.lock().unwrap().push(id.into());
    }
    fn remember(&self, command: &str) -> Result<String, String> {
        self.remembered.lock().unwrap().push(command.into());
        Ok("al_new".into())
    }
}

struct Rig {
    agent: Arc<Agent>,
    events: broadcast::Receiver<AgentEvent>,
    audit_path: std::path::PathBuf,
    sink: Arc<Sink>,
    _dir: tempfile::TempDir,
}

fn echo_entry() -> kagent_core::allowlist::Entry {
    let mut e = check_entry(&EntryInput { program: "echo".into(), args: vec![Pattern::Literal { value: "hello-allow".into() }], rest: None, note: String::new() }).unwrap();
    e.id = "al_echo".into();
    e
}

fn rig(mode: PermissionMode) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let (etx, erx) = broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(kagent_core::tools::shell::Shell::new()));
    let audit_path = dir.path().join("audit.jsonl");
    let cfg = common::config();
    let engine = Arc::new(PermissionEngine::new(mode, vec![]));
    let sink = Arc::new(Sink::default());
    engine.allow_list().set_entries(vec![echo_entry()]);
    engine.allow_list().set_sink(sink.clone());
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: Some(Arc::new(AuditLog::open(&audit_path).unwrap())),
        model: Arc::new(common::ScriptedModel::new(vec![])),
        tools: Arc::new(tools),
        permissions: engine,
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { agent, events: erx, audit_path, sink, _dir: dir }
}

fn shell(command: &str) -> ToolCall {
    ToolCall { id: format!("c_{}", uuid_like(command)), name: "shell".into(), input: json!({"command": command}) }
}

fn uuid_like(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect::<String>().chars().take(24).collect()
}

/// Run `call` in `session`; a card is answered with `decision` by `via`. The card, if one came up.
async fn run(r: &Rig, session: &str, call: &ToolCall, decision: ApprovalDecision, via: ApprovalVia) -> (ToolCallStatus, String, Option<ApprovalRequest>) {
    let mut events = r.events.resubscribe();
    let broker = r.agent.broker().clone();
    let answerer = tokio::spawn(async move {
        loop {
            match tokio::time::timeout(Duration::from_millis(1500), events.recv()).await {
                Ok(Ok(AgentEvent::ApprovalRequested(request))) => {
                    broker.resolve(&request.request_id, decision.clone(), via);
                    return Some(request);
                }
                Ok(Ok(_)) => {}
                _ => return None,
            }
        }
    });
    let (msg, status) = r.agent.execute_call(session, "t1", call, &CancellationToken::new(), PrivilegeMethod::None).await;
    (status, msg.content, answerer.await.unwrap())
}

fn audit(r: &Rig) -> Vec<Value> {
    std::fs::read_to_string(&r.audit_path).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[tokio::test]
async fn a_listed_command_runs_without_a_card_and_the_audit_names_the_entry() {
    let r = rig(PermissionMode::Ask);
    let deny = ApprovalDecision::Deny { reason: None };
    let (status, out, card) = run(&r, "s1", &shell("echo hello-allow"), deny.clone(), ApprovalVia::Click).await;
    assert!(card.is_none(), "no card");
    assert_eq!(status, ToolCallStatus::Ok);
    assert!(out.contains("hello-allow"), "{out}");
    assert_eq!(*r.sink.used.lock().unwrap(), vec!["al_echo".to_string()], "the use is counted");
    let rec = audit(&r);
    let tc: Vec<&Value> = rec.iter().filter(|x| x["kind"] == "toolCall").collect();
    assert_eq!(tc[0]["data"]["allowEntry"], "al_echo");
    // Anything more than the entry's words: the card, as before.
    for cmd in ["echo hello-allow; id", "echo hello-allow other", "echo hello-allow > /tmp/kagent-allow-x", "echo $(id)"] {
        let (status, _, card) = run(&r, "s1", &shell(cmd), deny.clone(), ApprovalVia::Click).await;
        assert!(card.is_some(), "{cmd}: a card");
        assert_eq!(status, ToolCallStatus::Denied, "{cmd}");
    }
    let rec = audit(&r);
    assert_eq!(rec.iter().filter(|x| x["kind"] == "toolCall" && x["data"]["allowEntry"].is_string()).count(), 1, "only the listed run names an entry");
    // `sudo: true` and `background: true` never match.
    let call = ToolCall { id: "c_bg".into(), name: "shell".into(), input: json!({"command": "echo hello-allow", "background": true}) };
    let (_, _, card) = run(&r, "s1", &call, deny.clone(), ApprovalVia::Click).await;
    assert!(card.is_some(), "background asks");
}

#[tokio::test]
async fn read_only_mode_refuses_and_a_task_session_is_not_the_lists_place() {
    let r = rig(PermissionMode::ReadOnly);
    let (status, _, card) = run(&r, "s1", &shell("echo hello-allow"), ApprovalDecision::AllowOnce, ApprovalVia::Click).await;
    assert_eq!((status, card.is_none()), (ToolCallStatus::Denied, true), "read-only mode: refused, entry or not");
    let r = rig(PermissionMode::Ask);
    let task = r.agent.store().create_with("task", SessionOrigin::Task, None).await.unwrap();
    let (status, _, card) = run(&r, &task.id, &shell("echo hello-allow"), ApprovalDecision::Deny { reason: None }, ApprovalVia::Click).await;
    assert!(card.is_some() && status == ToolCallStatus::Denied, "a task asks");
    let tg = r.agent.store().create_with("tg", SessionOrigin::Telegram, None).await.unwrap();
    let (_, _, card) = run(&r, &tg.id, &shell("echo hello-allow"), ApprovalDecision::Deny { reason: None }, ApprovalVia::Click).await;
    assert!(card.is_some(), "a Telegram session asks");
    let (_, card) = {
        let mut events = r.events.resubscribe();
        let broker = r.agent.broker().clone();
        let answerer = tokio::spawn(async move {
            while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(1500), events.recv()).await {
                if let AgentEvent::ApprovalRequested(q) = ev {
                    broker.resolve(&q.request_id, ApprovalDecision::Deny { reason: None }, ApprovalVia::Click);
                    return Some(q);
                }
            }
            None
        });
        let out = r.agent.execute_agent_call("mcp", &shell("echo hello-allow"), &CancellationToken::new(), PrivilegeMethod::None).await;
        (out, answerer.await.unwrap())
    };
    assert!(card.is_some(), "an outside agent asks");
    assert!(r.sink.used.lock().unwrap().is_empty(), "no use counted");
}

#[tokio::test]
async fn the_cards_always_makes_the_narrowest_entry_on_a_click_only() {
    let r = rig(PermissionMode::Ask);
    let (status, _, card) = run(&r, "s1", &shell("hostname -s"), ApprovalDecision::AllowAlways, ApprovalVia::Click).await;
    assert!(card.as_ref().is_some_and(|c| c.can_remember), "Always is offered for a command that can be an entry");
    assert_eq!(status, ToolCallStatus::Ok);
    assert_eq!(*r.sink.remembered.lock().unwrap(), vec!["hostname -s".to_string()], "the exact command, through the store");
    assert!(r.agent.permissions().rules().is_empty(), "no two-word rule");
    // Said by voice: counts as once.
    let (_, _, card) = run(&r, "s1", &shell("hostname -f"), ApprovalDecision::AllowAlways, ApprovalVia::Voice).await;
    assert!(card.is_some());
    assert_eq!(r.sink.remembered.lock().unwrap().len(), 1, "a voice Always remembers nothing");
    // A command that can never be an entry: no Always on its card.
    for cmd in ["python3 -c 1", "bash -c ls", "hostname | tr a b"] {
        let (_, _, card) = run(&r, "s1", &shell(cmd), ApprovalDecision::Deny { reason: None }, ApprovalVia::Click).await;
        assert!(card.is_some_and(|c| !c.can_remember), "{cmd}");
    }
}

#[tokio::test]
async fn from_voice_a_listed_command_is_not_asked_and_runs() {
    let r = rig(PermissionMode::Ask);
    let voice = r.agent.store().create_with("voice", SessionOrigin::Voice, None).await.unwrap();
    let (_, ask) = r.agent.voice_gate(&voice.id, &shell("echo hello-allow")).unwrap();
    assert!(!ask, "a matched call is not asked out loud");
    for cmd in ["echo hello-allow; id", "echo other", "echo hello-allow > /tmp/kagent-allow-v"] {
        let (_, ask) = r.agent.voice_gate(&voice.id, &shell(cmd)).unwrap();
        assert!(ask, "{cmd}: asked as before");
    }
    let sudo = ToolCall { id: "c_sudo".into(), name: "shell".into(), input: json!({"command": "echo hello-allow", "sudo": true}) };
    assert!(r.agent.voice_gate(&voice.id, &sudo).unwrap().1, "sudo: true asks");
    // The live model's call (turn "live", origin voice): no card, it runs.
    let mut events = r.events.resubscribe();
    let (msg, status) = r.agent.execute_call(&voice.id, "live", &shell("echo hello-allow"), &CancellationToken::new(), PrivilegeMethod::None).await;
    assert_eq!(status, ToolCallStatus::Ok, "{}", msg.content);
    assert!(msg.content.contains("hello-allow"));
    let mut carded = false;
    while let Ok(ev) = events.try_recv() {
        carded |= matches!(ev, AgentEvent::ApprovalRequested(_));
    }
    assert!(!carded, "no card");
    let rec = audit(&r);
    let last = rec.iter().rev().find(|x| x["kind"] == "toolCall").unwrap();
    assert_eq!((last["data"]["origin"].as_str(), last["data"]["allowEntry"].as_str()), (Some("voice"), Some("al_echo")));
}
