use super::*;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{AgentConfig, AgentDeps};
use kagent_core::audit::AuditLog;
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{ApprovalKind, ApprovalRequest, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Message, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{Risk, ToolRegistry};

struct Hang;

#[async_trait]
impl ModelClient for Hang {
    async fn complete(&self, _request: ModelRequest, _deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        cancel.cancelled().await;
        anyhow::bail!("cancelled")
    }
}

struct Rig {
    agent: Arc<Agent>,
    id: String,
    audit: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

/// A conversation of four messages in folder `/work/acme` with model `p::m`, a todo list, a plan, a pin and an allowance-like
/// state, so that a fork has something to leave behind.
async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let mut meta = store.create("Wi-Fi").await.unwrap();
    meta.project = Some("/work/acme".into());
    meta.model = Some("p::m".into());
    meta.pinned = true;
    meta.planning = true;
    meta.todo = vec![kagent_core::todo::TodoItem { content: "x".into(), status: Default::default(), priority: Default::default() }];
    store.save_meta(&meta).await.unwrap();
    store.append(&meta.id, &[Message::user("one"), Message::assistant("two", vec![]), Message::user("three"), Message::assistant("four", vec![])]).await.unwrap();
    let (events, _rx) = broadcast::channel(16);
    let cfg = AgentConfig { model_ref: "fake::test".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let audit = dir.path().join("audit.jsonl");
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: Some(Arc::new(AuditLog::open(&audit).unwrap())),
        model: Arc::new(Hang),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { agent, id: meta.id, audit, _dir: dir }
}

fn refusal<T>(r: Result<T, HttpError>) -> (StatusCode, &'static str, String) {
    match r {
        Ok(_) => panic!("not refused"),
        Err(HttpError(s, c, m)) => (s, c, m),
    }
}

async fn files_of(r: &Rig) -> (Vec<u8>, Vec<u8>) {
    let (log, meta) = r.agent.store().files(&r.id);
    (std::fs::read(log).unwrap(), std::fs::read(meta).unwrap())
}

fn text(m: &Message) -> &str {
    &m.content
}

#[tokio::test]
async fn a_fork_holds_the_history_up_to_and_including_the_message_and_the_original_is_unchanged() {
    let r = rig().await;
    let before = files_of(&r).await;
    let out = fork(&r.agent, &r.id, &json!({"messageIndex": 1, "name": "  Wi-Fi   (fork) "})).await.ok().unwrap();
    let copy = r.agent.store().load_messages(&out.session.id).await.unwrap();
    assert_eq!(copy.iter().map(text).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(out.session.title, "Wi-Fi (fork)", "the name is one line");
    assert_eq!(out.session.forked_from.as_ref().map(|f| (f.session.as_str(), f.title.as_str(), f.message_index)), Some((r.id.as_str(), "Wi-Fi", 1)));
    assert_eq!(files_of(&r).await, before, "the original, its messages and its meta, is byte for byte the same");
    assert_eq!(out.original.title, "Wi-Fi");
    assert_eq!(r.agent.store().list().await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_fork_keeps_folder_and_model_so_the_project_rule_holds_and_leaves_the_state_behind() {
    let r = rig().await;
    let out = fork(&r.agent, &r.id, &json!({"messageIndex": 3, "name": "f"})).await.ok().unwrap().session;
    assert_eq!((out.project.as_deref(), out.model.as_deref()), (Some("/work/acme"), Some("p::m")), "same folder and model: the same provider rule");
    assert!(!out.pinned, "pinned is off");
    assert!(!out.planning && out.todo.is_empty() && out.approved_plan.is_none(), "plan and todo start empty");
    // "Allow for this conversation" is kept by the engine under the id of the conversation: the fork's id has none.
    let call = kagent_core::tool::CallAssessment { read_only: false, needs_approval: true, always_ask: false, privileged: false, concurrency_safe: false, risk: Risk::Medium, summary: String::new(), rule_key: "shell ls".into(), destructive: false, ask_first: false, research: false, remote_asks: false, ask_reason: None, root_action: false, unsayable: false, kagent_says: false, guard_action: false, full_asks: false, owner_only: false, attended_only: false, widens: false, danger: None, refuse: None, timeout_ms: None };
    r.agent.permissions().set_planning(&r.id, false);
    r.agent.permissions().add_session_rule(&r.id, kagent_core::permission::AllowRule { tool: "shell".into(), prefix: "shell ls".into() });
    assert!(matches!(r.agent.permissions().evaluate(&r.id, "shell", &call), kagent_core::permission::Decision::Allow { .. }), "the original has the allowance");
    assert!(matches!(r.agent.permissions().evaluate(&out.id, "shell", &call), kagent_core::permission::Decision::Ask { .. }), "the fork asks again");
}

#[tokio::test]
async fn an_edit_keeps_the_original_as_before_edit_and_forks_the_history_before_the_message() {
    let r = rig().await;
    let out = fork(&r.agent, &r.id, &json!({"messageIndex": 2, "name": "Better question", "edit": true})).await.ok().unwrap();
    let copy = r.agent.store().load_messages(&out.session.id).await.unwrap();
    assert_eq!(copy.iter().map(text).collect::<Vec<_>>(), ["one", "two"], "what came before the edited message");
    assert_eq!(out.session.title, "Better question");
    assert_eq!(out.original.title, "Wi-Fi (before edit)");
    assert!(out.original.renamed);
    assert_eq!(r.agent.store().meta(&r.id).await.unwrap().title, "Wi-Fi (before edit)");
    assert_eq!(r.agent.store().load_messages(&r.id).await.unwrap().len(), 4, "the old conversation stays whole");
    // Only a message of the owner can be edited.
    let e = refusal(fork(&r.agent, &r.id, &json!({"messageIndex": 1, "name": "x", "edit": true})).await);
    assert_eq!((e.0, e.1), (StatusCode::BAD_REQUEST, "invalid_input"));
    assert_eq!(r.agent.store().list().await.unwrap().len(), 2, "the refused edit made nothing");
}

#[test]
fn the_old_title_is_cut_so_that_the_suffix_fits() {
    assert_eq!(before_edit("Wi-Fi"), "Wi-Fi (before edit)");
    let long = "x".repeat(200);
    let cut = before_edit(&long);
    assert_eq!(cut.chars().count(), TITLE_CHARS);
    assert!(cut.ends_with(" (before edit)"));
}

#[tokio::test]
async fn the_body_and_the_message_are_checked_before_anything_is_made() {
    let r = rig().await;
    for body in [json!({}), json!({"messageIndex": 1}), json!({"name": "x"}), json!({"messageIndex": -1, "name": "x"}), json!({"messageIndex": 1, "name": "x", "more": 1}), json!({"messageIndex": "1", "name": "x"})] {
        assert_eq!(refusal(fork(&r.agent, &r.id, &body).await).0, StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(refusal(fork(&r.agent, &r.id, &json!({"messageIndex": 1, "name": "   "})).await).0, StatusCode::BAD_REQUEST);
    assert_eq!(refusal(fork(&r.agent, &r.id, &json!({"messageIndex": 1, "name": "x".repeat(121)})).await).0, StatusCode::BAD_REQUEST);
    let e = refusal(fork(&r.agent, &r.id, &json!({"messageIndex": 4, "name": "x"})).await);
    assert_eq!((e.0, e.2.as_str()), (StatusCode::BAD_REQUEST, "the conversation has 4 messages: there is no message 4"));
    let e = refusal(fork(&r.agent, "no-such", &json!({"messageIndex": 0, "name": "x"})).await);
    assert_eq!((e.0, e.1), (StatusCode::NOT_FOUND, "not_found"));
    assert_eq!(r.agent.store().list().await.unwrap().len(), 1, "no refusal made a session");
}

#[tokio::test]
async fn no_fork_while_a_turn_runs_or_an_approval_waits() {
    let r = rig().await;
    let _turn = r.agent.send_with(&r.id, "go".into(), Via::Text, Default::default()).await.unwrap();
    for _ in 0..100 {
        if r.agent.is_running(&r.id).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(r.agent.is_running(&r.id).await);
    let e = refusal(fork(&r.agent, &r.id, &json!({"messageIndex": 1, "name": "x"})).await);
    assert_eq!((e.0, e.1), (StatusCode::CONFLICT, "conflict"));
    assert!(e.2.contains("running"), "{}", e.2);
    r.agent.cancel(&r.id).await;
    for _ in 0..100 {
        if !r.agent.is_running(&r.id).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // An approval that waits.
    let broker = r.agent.broker().clone();
    let waiting = tokio::spawn({
        let id = r.id.clone();
        async move {
            let req = ApprovalRequest { request_id: "r1".into(), session_id: id, call_id: "c".into(), tool: "t".into(), kind: ApprovalKind::Tool, input: Value::Null, summary: String::new(), reason: String::new(), risk: Risk::Low, privileged: false, destructive: false, can_remember: true, rule_key: String::new(), preview: None, agent: None, root_action: false, voice_ok: false, click_only: false, widens: false };
            broker.request(req, &CancellationToken::new()).await
        }
    });
    while r.agent.broker().pending().is_empty() {
        tokio::task::yield_now().await;
    }
    let e = refusal(fork(&r.agent, &r.id, &json!({"messageIndex": 1, "name": "x"})).await);
    assert_eq!(e.0, StatusCode::CONFLICT);
    assert!(e.2.contains("approval"), "{}", e.2);
    waiting.abort();
}

#[tokio::test]
async fn the_session_of_a_subagent_a_run_or_a_coder_cannot_be_forked() {
    let r = rig().await;
    let sub = r.agent.store().create_with("job", SessionOrigin::Subagent, Some(r.id.clone())).await.unwrap();
    let run = r.agent.store().create_with("run", SessionOrigin::Run, None).await.unwrap();
    for id in [&sub.id, &run.id] {
        r.agent.store().append(id, &[Message::user("a")]).await.unwrap();
        let e = refusal(fork(&r.agent, id, &json!({"messageIndex": 0, "name": "x"})).await);
        assert_eq!((e.0, e.1), (StatusCode::CONFLICT, "conflict"), "{id}");
    }
    let mut coder = r.agent.store().create_with("coder", SessionOrigin::Chat, None).await.unwrap();
    coder.coder = Some(kagent_core::agent::children::CoderMeta { tool: kagent_core::agent::children::CoderTool::Claude, session_id: None, profile: "p".into(), model_asked: None, model_used: None, project: "/x".into(), resume: None, worktree: None, branch: None, base: None, dirty_project: false, lfs: false, review: None });
    r.agent.store().save_meta(&coder).await.unwrap();
    r.agent.store().append(&coder.id, &[Message::user("a")]).await.unwrap();
    assert_eq!(refusal(fork(&r.agent, &coder.id, &json!({"messageIndex": 0, "name": "x"})).await).0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_audit_log_gets_one_line_without_any_text() {
    let r = rig().await;
    let out = fork(&r.agent, &r.id, &json!({"messageIndex": 2, "name": "Better", "edit": true})).await.ok().unwrap();
    let raw = std::fs::read_to_string(&r.audit).unwrap();
    let lines: Vec<Value> = raw.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 1, "{raw}");
    assert_eq!((lines[0]["kind"].as_str(), lines[0]["sessionId"].as_str()), (Some("change"), Some(r.id.as_str())));
    assert_eq!(lines[0]["data"], json!({"action": "fork", "session": r.id, "messageIndex": 2, "newId": out.session.id, "edit": true}));
    assert!(!raw.contains("three"), "no message text");
    // A refused fork writes nothing.
    let _ = fork(&r.agent, &r.id, &json!({"messageIndex": 9, "name": "x"})).await;
    assert_eq!(std::fs::read_to_string(&r.audit).unwrap().lines().count(), 1);
}

/// The window and the phone app know a stranger's text by this word alone (mail-watch.md section 8).
#[tokio::test]
async fn the_answer_for_a_mail_conversation_says_origin_mail() {
    let r = rig().await;
    let mut meta = r.agent.store().meta(&r.id).await.unwrap();
    meta.origin = SessionOrigin::Mail;
    r.agent.store().save_meta(&meta).await.unwrap();
    for body in [json!({"messageIndex": 1, "name": "f"}), json!({"messageIndex": 2, "name": "e", "edit": true})] {
        let out = fork(&r.agent, &r.id, &body).await.ok().unwrap();
        assert_eq!(serde_json::to_value(&out.session).unwrap()["origin"], "mail", "{body}");
        assert_eq!(out.original.origin, SessionOrigin::Mail, "{body}");
    }
}
