//! Remote access (remote.md section 9.2): the words of a Paired device that join a turn of the window put the rest of that turn under its
//! signature, in every permission mode. The real agent, with the real `skill_save` and the real shell.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentDeps, SendOutcome, TurnHandle};
use kagent_core::ask::{AskAccess, AskOwner};
use kagent_core::audit::remote::{scope, RemoteOrigin};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Role, ToolCall, ToolCallStatus, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::skills::author::SkillSave;
use kagent_core::skills::{SkillLibrary, SkillRoot, SkillSource};
use kagent_core::tool::{PrivilegeMethod, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use kagent_core::tools::shell::Shell;
use serde_json::{json, Value};
use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;

/// A read-only call that ends when the test says so: the turn is in it while the phone writes.
struct Wait {
    contract: ToolContract,
    entered: Arc<Mutex<usize>>,
    go: Arc<Notify>,
}

#[async_trait]
impl Tool for Wait {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        *self.entered.lock().unwrap() += 1;
        self.go.notified().await;
        Ok(ToolOutput::ok("waited"))
    }
}

struct Rig {
    agent: Arc<Agent>,
    store: SessionStore,
    session: String,
    entered: Arc<Mutex<usize>>,
    go: Arc<Notify>,
    dir: tempfile::TempDir,
}

fn call(name: &str, input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: format!("c_{}", uuid::Uuid::new_v4().simple()), name: name.into(), input }], ..Default::default() }
}

fn wait() -> ModelResponse {
    call("wait", json!({}))
}

fn save() -> ModelResponse {
    call("skill_save", json!({"name": "from-afar", "description": "for the test", "body": "1. Do it."}))
}

fn done() -> ModelResponse {
    ModelResponse { text: "done".into(), ..Default::default() }
}

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_a".into(), name: "Pixel".into(), remote_session: Some("rs_1".into()), ..Default::default() }
}

/// A conversation in the project folder `app`, in `mode`, whose model answers from `script`.
async fn rig(mode: PermissionMode, script: Vec<ModelResponse>) -> Rig {
    rig_of(mode, common::ScriptedModel::new(script)).await
}

async fn rig_of(mode: PermissionMode, model: common::ScriptedModel) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("app");
    std::fs::create_dir_all(project.join("build")).unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let mut meta = store.create("t").await.unwrap();
    let session = meta.id.clone();
    meta.project = Some(project.to_string_lossy().into());
    store.save_meta(&meta).await.unwrap();
    let skills = dir.path().join("skills");
    let library = Arc::new(RwLock::new(SkillLibrary::scan(&[SkillRoot { path: skills.clone(), source: SkillSource::User }], &[])));
    let (entered, go) = (Arc::new(Mutex::new(0)), Arc::new(Notify::new()));
    let asks = AskAccess::default();
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(Wait { contract: ToolContract::read_only("wait", "waits", json!({"type": "object", "properties": {}})), entered: entered.clone(), go: go.clone() }));
    tools.register(Arc::new(SkillSave::new(library, skills, Arc::new(|| {}))));
    tools.register(Arc::new(Shell::new()));
    tools.register(Arc::new(AskOwner::new(asks.clone())));
    let (events, _) = broadcast::channel(256);
    let config = common::config();
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(mode, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(60)),
        store: store.clone(),
        events,
        config: Arc::new(move |_| config.clone()),
        on_rules_changed: None,
    });
    asks.attach(&agent);
    Rig { agent, store, session, entered, go, dir }
}

impl Rig {
    async fn until(&self, what: &str, pred: impl Fn() -> bool) {
        for _ in 0..1000 {
            if pred() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let said: Vec<String> = self.store.load_messages(&self.session).await.unwrap().into_iter().map(|m| m.content).collect();
        panic!("deadline: {what}; the conversation: {said:?}");
    }

    async fn window_sends(&self) -> TurnHandle {
        match self.agent.send(&self.session, "mine".into(), Via::Text).await.unwrap() {
            SendOutcome::Started { handle, .. } => handle,
            SendOutcome::Queued => panic!("nothing runs"),
        }
    }

    /// The turn is in its `n`th `wait`: `by` writes into it, then the call ends.
    async fn joins(&self, n: usize, by: &RemoteOrigin) {
        self.until("the turn waits", || *self.entered.lock().unwrap() == n).await;
        let sent = scope(Some(by.clone()), async { self.agent.send(&self.session, "now do this".into(), Via::Text).await }).await.unwrap();
        assert!(matches!(sent, SendOutcome::Queued), "it joins the turn of the window");
        self.go.notify_one();
    }

    async fn card(&self, tool: &str) -> ApprovalRequest {
        self.until(&format!("the card of {tool}"), || !self.agent.broker().pending().is_empty()).await;
        let card = self.agent.broker().pending().remove(0);
        assert_eq!(card.tool, tool);
        card
    }

    /// The card takes no yes of the phone without a signature, and nothing ran.
    async fn refuses_the_phone(&self, card: &ApprovalRequest, by: &RemoteOrigin) {
        for decision in [ApprovalDecision::AllowOnce, ApprovalDecision::AllowSession, ApprovalDecision::AllowAlways] {
            assert!(self.agent.broker().step_up_needed(&card.request_id, &decision));
            assert!(!scope(Some(by.clone()), async { self.agent.broker().resolve_proven(&card.request_id, decision, None) }).await);
        }
        assert!(!self.saved());
    }

    fn answers(&self, card: &ApprovalRequest, decision: ApprovalDecision) {
        assert!(self.agent.broker().resolve(&card.request_id, decision, ApprovalVia::Click));
    }

    fn saved(&self) -> bool {
        self.dir.path().join("skills/from-afar").exists()
    }

    fn build(&self) -> PathBuf {
        self.dir.path().join("app/build")
    }

    async fn result(&self, tool: &str) -> String {
        let all = self.store.load_messages(&self.session).await.unwrap();
        all.into_iter().rev().find(|m| m.role == Role::Tool && m.tool_name.as_deref() == Some(tool)).expect("a result").content
    }

    /// The device is out: its stay ends, then its work is looked for.
    async fn revoke(&self, by: &RemoteOrigin) -> usize {
        by.stay.end();
        self.agent.stop_started_by(&|b| b.is_some_and(|b| b.device == by.device)).await.turns
    }
}

#[tokio::test]
async fn a_skill_is_not_saved_unsigned_once_a_phone_wrote_into_the_turn_of_the_window() {
    for mode in [PermissionMode::Full, PermissionMode::Trusted] {
        // The window alone is not asked.
        let r = rig(mode, vec![save(), done()]).await;
        assert_eq!(r.window_sends().await.wait().await.status, TurnStatus::Completed);
        assert!(r.saved(), "{mode:?}");

        // Not only the first call after the words: the turn stays so to its end, and the click at the window counts as before.
        let r = rig(mode, vec![wait(), wait(), save(), done(), save(), done()]).await;
        let turn = r.window_sends().await;
        r.joins(1, &phone()).await;
        r.until("the second wait", || *r.entered.lock().unwrap() == 2).await;
        r.go.notify_one();
        let card = r.card("skill_save").await;
        r.refuses_the_phone(&card, &phone()).await;
        r.answers(&card, ApprovalDecision::AllowOnce);
        assert_eq!(turn.wait().await.status, TurnStatus::Completed);
        assert!(r.saved(), "the owner at the machine allowed it");

        // The next turn of the window is its own again.
        std::fs::remove_dir_all(r.dir.path().join("skills/from-afar")).unwrap();
        assert_eq!(r.window_sends().await.wait().await.status, TurnStatus::Completed);
        assert!(r.saved());
    }
}

#[tokio::test]
async fn an_allowance_of_the_conversation_does_not_cover_a_turn_a_phone_wrote_into() {
    let r = rig(PermissionMode::Ask, vec![save(), save(), done(), wait(), save(), done()]).await;
    let turn = r.window_sends().await;
    let card = r.card("skill_save").await;
    r.answers(&card, ApprovalDecision::AllowSession);
    assert_eq!(turn.wait().await.status, TurnStatus::Completed, "the second one is covered");
    std::fs::remove_dir_all(r.dir.path().join("skills/from-afar")).unwrap();
    let turn = r.window_sends().await;
    r.joins(1, &phone()).await;
    let card = r.card("skill_save").await;
    r.refuses_the_phone(&card, &phone()).await;
    r.answers(&card, ApprovalDecision::Deny { reason: None });
    turn.wait().await;
    assert!(!r.saved());
}

#[tokio::test]
async fn a_delete_in_the_project_is_asked_about_in_full_once_a_phone_wrote_into_the_turn() {
    let delete = |r: &Rig| call("shell", json!({"command": "rm -r build", "cwd": r.dir.path().join("app").to_string_lossy()}));
    for joined in [false, true] {
        let model = common::ScriptedModel::new(vec![]);
        let r = rig_of(PermissionMode::Full, model.clone()).await;
        *model.queue.lock().unwrap() = [wait(), delete(&r), done()].into_iter().map(Ok).collect();
        let turn = r.window_sends().await;
        if joined {
            r.joins(1, &phone()).await;
            let card = r.card("shell").await;
            assert!(card.destructive);
            r.refuses_the_phone(&card, &phone()).await;
            assert!(r.build().exists());
            r.answers(&card, ApprovalDecision::Deny { reason: None });
        } else {
            r.go.notify_one();
        }
        assert_eq!(turn.wait().await.status, TurnStatus::Completed);
        assert_eq!(r.build().exists(), joined);
    }
}

#[tokio::test]
async fn after_a_revoke_no_signed_call_of_the_turn_can_pass_and_the_turn_goes_on() {
    let r = rig(PermissionMode::Full, vec![wait(), save(), save(), call("shell", json!({"command": "echo still here"})), done()]).await;
    let turn = r.window_sends().await;
    let a = phone();
    r.joins(1, &a).await;
    let card = r.card("skill_save").await;
    assert_eq!(r.revoke(&a).await, 0, "the turn is the window's");
    assert!(!r.agent.broker().resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click), "the card is gone");
    // The second call is refused without a card: nobody answers one here.
    let end = tokio::time::timeout(Duration::from_secs(20), turn.wait()).await.expect("no card holds the turn");
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(!r.saved());
    assert!(r.result("skill_save").await.contains("was revoked"), "{}", r.result("skill_save").await);
    assert!(r.result("shell").await.contains("still here"), "a call nobody signs goes on");
    // After the turn a call at the machine is the owner's again (the live voice calls tools like this).
    let mine = save().tool_calls.remove(0);
    let (_, status) = r.agent.execute_call(&r.session, "direct", &mine, &CancellationToken::new(), PrivilegeMethod::None).await;
    assert_eq!(status, ToolCallStatus::Ok);
    assert!(r.saved());
}

#[tokio::test]
async fn a_yes_at_the_window_does_not_pass_when_the_phone_went_out_while_the_card_waited() {
    let r = rig(PermissionMode::Full, vec![wait(), save(), done()]).await;
    let turn = r.window_sends().await;
    let a = phone();
    r.joins(1, &a).await;
    let card = r.card("skill_save").await;
    // The stay ends first; the cards are looked for after it.
    a.stay.end();
    r.answers(&card, ApprovalDecision::AllowOnce);
    turn.wait().await;
    assert!(!r.saved());
}

#[tokio::test]
async fn the_words_of_a_phone_in_an_answer_or_a_no_join_the_turn_too() {
    let ask = || call("ask_owner", json!({"questions": [{"question": "What now?", "header": "Now", "options": [{"label": "Nothing"}, {"label": "Something"}]}]}));
    let outside = || call("shell", json!({"command": "rm -r /nonexistent-of-this-test/x"}));
    let words = || Some("no, save the skill".to_string());
    for (first, decision, asked) in [
        (ask(), ApprovalDecision::Answer { answer: "save the skill".into() }, true),
        (outside(), ApprovalDecision::Deny { reason: words() }, true),
        (outside(), ApprovalDecision::Deny { reason: None }, false),
    ] {
        let tool = first.tool_calls[0].name.clone();
        let r = rig(PermissionMode::Full, vec![first, save(), done()]).await;
        let turn = r.window_sends().await;
        let card = r.card(&tool).await;
        assert!(scope(Some(phone()), async { r.agent.broker().resolve_proven(&card.request_id, decision, None) }).await);
        if asked {
            let card = r.card("skill_save").await;
            r.refuses_the_phone(&card, &phone()).await;
            r.answers(&card, ApprovalDecision::Deny { reason: None });
        }
        turn.wait().await;
        assert_eq!(r.saved(), !asked, "{tool}");
    }
}
