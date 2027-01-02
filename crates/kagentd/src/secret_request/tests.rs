//! The masked secret request with a keyring of the tests' own (secret-request.md section 11): the value is nowhere but the vault.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::audit::AuditLog;
use kagent_core::model::{CallSource, CALL_SOURCE};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{Tool, ToolContext};
use serde_json::json;
use tokio::sync::broadcast;

use super::tool::{SecretRequestTool, AT_THE_WINDOW, BAD_INPUT, NOT_GIVEN, NO_KEYRING};
use super::*;

pub(super) const VALUE: &str = "hunter2-made-up-7719";

#[derive(Default)]
pub(super) struct Table {
    pub kept: Mutex<BTreeMap<String, String>>,
    pub off: bool,
    /// How long the keyring takes to store, in ms, and whether it then refuses.
    pub slow_ms: std::sync::atomic::AtomicU64,
    pub refuses: std::sync::atomic::AtomicBool,
    /// It says "stored" and keeps something else.
    pub garbles: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl Vault for Table {
    async fn ready(&self) -> bool {
        !self.off
    }
    async fn has(&self, name: &str) -> anyhow::Result<bool> {
        Ok(self.kept.lock().unwrap().contains_key(name))
    }
    async fn get(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(self.kept.lock().unwrap().get(name).cloned())
    }
    async fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        tokio::time::sleep(Duration::from_millis(self.slow_ms.load(std::sync::atomic::Ordering::SeqCst))).await;
        anyhow::ensure!(!self.refuses.load(std::sync::atomic::Ordering::SeqCst), "the keyring is locked");
        let kept = if self.garbles.load(std::sync::atomic::Ordering::SeqCst) { "another item's value".to_string() } else { value.to_string() };
        self.kept.lock().unwrap().insert(name.into(), kept);
        Ok(())
    }
    async fn delete(&self, name: &str) -> anyhow::Result<()> {
        self.kept.lock().unwrap().remove(name);
        Ok(())
    }
    async fn all(&self) -> anyhow::Result<Vec<(String, String)>> {
        Ok(self.kept.lock().unwrap().clone().into_iter().collect())
    }
}

pub(super) struct Bench {
    pub run: super::run::SecretRun,
    pub broker: Arc<kagent_core::permission::PermissionBroker>,
    pub requests: Arc<SecretRequests>,
    pub tool: SecretRequestTool,
    pub vault: Arc<Table>,
    pub events: broadcast::Receiver<AgentEvent>,
    pub sessions: SessionStore,
    pub chat: String,
    pub dir: tempfile::TempDir,
}

pub(super) async fn bench(off: bool) -> Bench {
    bench_waiting(off, Duration::from_millis(300)).await
}

/// With the wait for the owner that a test wants.
pub(super) async fn bench_waiting(off: bool, wait: Duration) -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let chat = sessions.create("t").await.unwrap().id;
    let vault = Arc::new(Table { off, ..Default::default() });
    let (tx, events) = broadcast::channel(64);
    let audit = Arc::new(AuditLog::open(&dir.path().join("audit.jsonl")).unwrap());
    let tx2 = tx.clone();
    let mut requests = SecretRequests::new(vault.clone(), tx, Some(audit));
    requests.wait = wait;
    let requests = Arc::new(requests);
    let tool = SecretRequestTool::new(requests.clone(), sessions.clone());
    let broker = kagent_core::permission::PermissionBroker::new(tx2, Duration::from_millis(400));
    let cell = super::run::BrokerCell::default();
    let _ = cell.set(broker.clone());
    let run = super::run::SecretRun::new(requests.clone(), sessions.clone(), cell);
    Bench { run, broker, requests, tool, vault, events, sessions, chat, dir }
}

/// The run tool by itself, for the table of every changing tool (`remote/tests_every_tool.rs`): it is only assessed there.
pub(crate) async fn run_tool() -> super::run::SecretRun {
    bench(false).await.run
}

pub(super) fn ctx(session: &str) -> ToolContext {
    ToolContext { session_id: session.into(), ..ToolContext::standalone(Duration::from_secs(5), 10_000) }
}

impl Bench {
    /// The context of a call in a turn the owner typed at the machine, as the agent says it when it assesses the call.
    pub(super) fn ctx(&self, session: &str) -> ToolContext {
        let ctx = ctx(session);
        self.requests.saw(&kagent_core::tool::CallSite { session_id: session, call_id: &ctx.call_id, origin: kagent_core::permission::Origin::Chat, started_by: None });
        ctx
    }
}

/// The id of the card that was asked for.
pub(super) async fn card(events: &mut broadcast::Receiver<AgentEvent>) -> (String, String) {
    loop {
        if let AgentEvent::SecretRequest { id, state, .. } = events.recv().await.unwrap() {
            return (id, state);
        }
    }
}

/// Every file under `dir` as one text.
fn files(dir: &std::path::Path) -> String {
    let mut out = String::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            out.push_str(&files(&entry.path()));
        } else {
            out.push_str(&String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()));
        }
    }
    out
}

#[tokio::test]
async fn the_value_reaches_the_vault_and_the_model_gets_the_reference_only() {
    let mut b = bench(false).await;
    let call = b.tool.call(json!({"name": "shop-api", "reason": "to read the orders"}), b.ctx(&b.chat));
    let typed = async {
        let (id, state) = card(&mut b.events).await;
        assert_eq!(state, "asked");
        // A window that opens now is told of the card: its name and reason, never a value.
        assert_eq!(b.requests.pending(), [json!({"sessionId": b.chat, "id": id, "name": "shop-api", "reason": "to read the orders", "replace": false})]);
        b.requests.answer(&id, VALUE.as_bytes()).unwrap();
        // The card answers once.
        assert_eq!(b.requests.answer(&id, VALUE.as_bytes()), Err(NO_CARD));
    };
    let (out, ()) = tokio::join!(call, typed);
    let out = out.unwrap();
    assert_eq!((out.content.as_str(), out.is_error), ("stored: secret:shop-api", false));
    assert!(b.requests.pending().is_empty());
    assert_eq!(b.vault.kept.lock().unwrap().get("shop-api").map(String::as_str), Some(VALUE));
    // No event, no audit line and no file of the daemon's holds it; the redactor knows it.
    let mut seen = String::new();
    while let Ok(ev) = b.events.try_recv() {
        seen.push_str(&serde_json::to_string(&ev).unwrap());
    }
    let written = files(b.dir.path());
    assert!(seen.contains("\"state\":\"closed\"") && !seen.contains(VALUE) && !written.contains(VALUE));
    assert!(written.contains("\"agentSecret\":\"stored\"") && written.contains("shop-api"));
    let masked = kagent_core::redact::Masker::new(Vec::new).mask(&format!("the answer was {VALUE}."));
    assert!(!masked.contains(VALUE), "{masked}");
    // The list has the name and no value; delete removes it.
    assert_eq!(b.requests.list().await.unwrap(), ["shop-api"]);
    b.requests.delete("shop-api").await.unwrap();
    assert!(b.vault.kept.lock().unwrap().is_empty());
    assert_eq!(b.requests.delete("shop-api").await, Err((404, "no secret has this name")));
    assert_eq!(b.requests.delete("../x").await, Err(BAD_NAME));
}

#[tokio::test]
async fn a_bad_value_is_refused_with_fixed_words_and_the_card_still_waits() {
    let mut b = bench(false).await;
    let call = b.tool.call(json!({"name": "k", "reason": "r"}), b.ctx(&b.chat));
    let typed = async {
        let (id, _) = card(&mut b.events).await;
        let long = "x".repeat(MAX_BYTES + 1);
        for bad in [&b"short"[..], b"with\0nul-inside", &[0xff, 0xfe, 0xfd, 0xfc, 0xfb, 0xfa], long.as_bytes(), b"       "] {
            assert_eq!(b.requests.answer(&id, bad), Err(BAD_VALUE));
        }
        b.requests.dismiss(&id).unwrap();
    };
    let (out, ()) = tokio::join!(call, typed);
    assert_eq!(out.unwrap().content, NOT_GIVEN);
    assert!(b.vault.kept.lock().unwrap().is_empty());
    // Nobody answers: the same words after the wait.
    assert_eq!(b.tool.call(json!({"name": "k", "reason": "r"}), b.ctx(&b.chat)).await.unwrap().content, NOT_GIVEN);
}

#[tokio::test]
async fn only_a_turn_at_the_window_in_a_chat_can_ask() {
    let mut b = bench(false).await;
    let input = || json!({"name": "k", "reason": "r"});
    for origin in [SessionOrigin::Task, SessionOrigin::Telegram, SessionOrigin::Voice, SessionOrigin::Subagent, SessionOrigin::Run] {
        let other = b.sessions.create_with("o", origin, None).await.unwrap().id;
        assert_eq!(b.tool.call(input(), b.ctx(&other)).await.unwrap().content, AT_THE_WINDOW, "{origin:?}");
    }
    let child = b.sessions.create_with("c", SessionOrigin::Chat, Some(b.chat.clone())).await.unwrap().id;
    assert_eq!(b.tool.call(input(), b.ctx(&child)).await.unwrap().content, AT_THE_WINDOW);
    // A task's turn or a goal turn in the owner's own chat, and a subagent's call.
    for source in [CallSource::Task, CallSource::Subagent] {
        let out = CALL_SOURCE.scope(source, b.tool.call(input(), b.ctx(&b.chat))).await.unwrap();
        assert_eq!(out.content, AT_THE_WINDOW, "{source:?}");
    }
    assert!(b.events.try_recv().is_err(), "no card was raised for any of them");
    for bad in [json!({"name": "Has Space", "reason": "r"}), json!({"name": "k", "reason": " "}), json!({"name": "k"}), json!({"name": "k", "reason": "r", "value": "x"}), json!({"name": "provider/openai", "reason": "r"})] {
        assert_eq!(b.tool.call(bad, b.ctx(&b.chat)).await.unwrap().content, BAD_INPUT);
    }
}

#[tokio::test]
async fn without_a_keyring_nothing_is_asked_and_nothing_is_written() {
    let mut b = bench(true).await;
    assert_eq!(b.tool.call(json!({"name": "k", "reason": "r"}), b.ctx(&b.chat)).await.unwrap().content, NO_KEYRING);
    assert!(b.events.try_recv().is_err());
}

#[tokio::test]
async fn a_name_that_exists_is_marked_replace_on_the_card() {
    let mut b = bench(false).await;
    b.vault.kept.lock().unwrap().insert("k".into(), "the-old-value-1".into());
    let call = b.tool.call(json!({"name": "k", "reason": "r\u{202E}\nsecond line"}), b.ctx(&b.chat));
    let typed = async {
        loop {
            if let AgentEvent::SecretRequest { id, replace, reason, .. } = b.events.recv().await.unwrap() {
                assert!(replace && reason == "r second line");
                b.requests.answer(&id, b"the-new-value-2").unwrap();
                break;
            }
        }
    };
    let (out, ()) = tokio::join!(call, typed);
    assert!(!out.unwrap().is_error);
    assert_eq!(b.vault.kept.lock().unwrap().get("k").map(String::as_str), Some("the-new-value-2"));
    assert!(files(b.dir.path()).contains("\"agentSecret\":\"replaced\""));
}

/// Answer the next approval card as the window does, and give back the card.
pub(super) async fn click(events: &mut broadcast::Receiver<AgentEvent>, broker: &kagent_core::permission::PermissionBroker, allow: bool) -> kagent_core::permission::ApprovalRequest {
    use kagent_core::permission::{ApprovalDecision, ApprovalVia};
    loop {
        if let AgentEvent::ApprovalRequested(card) = events.recv().await.unwrap() {
            let decision = if allow { ApprovalDecision::AllowOnce } else { ApprovalDecision::Deny { reason: None } };
            assert!(broker.resolve(&card.request_id, decision, ApprovalVia::Click));
            return card;
        }
    }
}

#[tokio::test]
async fn a_command_gets_the_value_in_its_environment_and_the_output_is_masked() {
    use super::run::{DENIED, WARNING};
    let b = bench(false).await;
    b.vault.kept.lock().unwrap().insert("shop-api".into(), VALUE.into());
    let work = b.dir.path().to_str().unwrap().to_string();
    let input = json!({"command": "printf '%s|%s' \"$SHOP_TOKEN\" \"$0 $*\"; cat /proc/$$/cmdline | tr '\\0' ' '", "cwd": work, "secret_env": {"SHOP_TOKEN": "secret:shop-api"}});
    let call = b.run.call(input.clone(), b.ctx(&b.chat));
    let mut events = b.events.resubscribe();
    let (out, card) = tokio::join!(call, click(&mut events, &b.broker, true));
    let out = out.unwrap();
    // The program had the value; what comes back has the reference's name in its place, and the command line never had it.
    assert!(!out.is_error && out.content.contains("[secret:shop-api]|") && !out.content.contains(VALUE), "{}", out.content);
    // The card names the secret and the variable, is for a click at the machine only, and holds no value.
    let shown = serde_json::to_string(&card).unwrap();
    assert!(card.click_only && !card.voice_ok && !card.can_remember && card.reason.contains("the secret shop-api as $SHOP_TOKEN") && card.reason.contains(WARNING));
    assert!(b.broker.at_the_machine_only(&card.request_id) || !shown.contains(VALUE));
    assert!(!shown.contains(VALUE) && !files(b.dir.path()).contains(VALUE));
    assert!(files(b.dir.path()).contains("\"agentSecret\":\"used\""));
    // The daemon's own environment does not have it.
    assert!(std::env::var("SHOP_TOKEN").is_err());
    // It asks again at the next call, and a no runs nothing.
    let marker = b.dir.path().join("ran");
    let again = json!({"command": format!("touch {}", marker.display()), "cwd": work, "secret_env": {"SHOP_TOKEN": "secret:shop-api"}});
    let (out, _) = tokio::join!(b.run.call(again.clone(), b.ctx(&b.chat)), click(&mut events, &b.broker, false));
    assert_eq!(out.unwrap().content, DENIED);
    // Nobody answers: denied at the card's time limit.
    assert_eq!(b.run.call(again, b.ctx(&b.chat)).await.unwrap().content, DENIED);
    assert!(!marker.exists());
}

#[tokio::test]
async fn what_may_not_get_a_secret_is_refused_before_any_card() {
    use super::run::{AS_ROOT, BAD_INPUT, BAD_VAR, NOT_IN_TEXT, NO_SUCH};
    let mut b = bench(false).await;
    b.vault.kept.lock().unwrap().insert("k".into(), VALUE.into());
    let run = |input: serde_json::Value, session: String| b.run.call(input, b.ctx(&session));
    let env = json!({"TOKEN": "secret:k"});
    for (input, why) in [
        (json!({"command": "true", "secret_env": {}}), BAD_INPUT),
        (json!({"command": "true", "secret_env": {"lower": "secret:k"}}), BAD_INPUT),
        (json!({"command": "true", "secret_env": {"TOKEN": "k"}}), BAD_INPUT),
        (json!({"command": "true", "secret_env": {"TOKEN": "secret:provider/openai"}}), BAD_INPUT),
        (json!({"command": "true", "secret_env": env, "background": true}), BAD_INPUT),
        (json!({"command": "true", "secret_env": env, "sudo": true}), BAD_INPUT),
        (json!({"command": "true", "secret_env": {"LD_PRELOAD": "secret:k"}}), BAD_VAR),
        (json!({"command": "true", "secret_env": {"PATH": "secret:k"}}), BAD_VAR),
        (json!({"command": "true", "secret_env": {"BASH_ENV": "secret:k"}}), BAD_VAR),
        (json!({"command": "true", "secret_env": {"KAGENT_HOME": "secret:k"}}), BAD_VAR),
        (json!({"command": "curl -H 'Authorization: secret:k' https://example.org", "secret_env": env}), NOT_IN_TEXT),
        (json!({"command": "sudo cat /etc/shadow", "secret_env": env}), AS_ROOT),
        (json!({"command": "true", "secret_env": {"TOKEN": "secret:none"}}), NO_SUCH),
    ] {
        assert_eq!(run(input.clone(), b.chat.clone()).await.unwrap().content, why, "{input}");
    }
    // A command that reads the keyring itself is refused as `shell` refuses it.
    let out = run(json!({"command": "secret-tool lookup app kagent", "secret_env": env}), b.chat.clone()).await.unwrap();
    assert!(out.is_error && out.content.starts_with("refused: this reads the desktop keyring"), "{}", out.content);
    // Unattended work and a conversation that is not the window's chat get no secret.
    let task = b.sessions.create_with("t", SessionOrigin::Task, None).await.unwrap().id;
    assert_eq!(run(json!({"command": "true", "secret_env": env}), task).await.unwrap().content, AT_THE_WINDOW);
    let out = CALL_SOURCE.scope(CallSource::Task, run(json!({"command": "true", "secret_env": env}), b.chat.clone())).await.unwrap();
    assert_eq!(out.content, AT_THE_WINDOW);
    assert!(b.events.try_recv().is_err(), "no card was raised for any of them");
}

#[test]
fn a_piece_of_the_value_at_a_cut_of_the_output_is_masked_too() {
    use super::run::masked;
    let mark = "[secret:shop-api]";
    assert_eq!(masked(&format!("a {VALUE} b {VALUE}"), "shop-api", VALUE), format!("a {mark} b {mark}"));
    // The output was kept from its end: it starts in the middle of the value. Or it ends there.
    let (tail, head) = (&VALUE[VALUE.len() - 7..], &VALUE[..5]);
    assert_eq!(masked(&format!("{tail} and more"), "shop-api", VALUE), format!("{mark} and more"));
    assert_eq!(masked(&format!("token={head}"), "shop-api", VALUE), format!("token={mark}"));
    assert_eq!(masked(&format!("{tail} x {VALUE} y {head}"), "shop-api", VALUE), format!("{mark} x {mark} y {mark}"));
    // A piece under four characters is left, and so is one in the middle of other text.
    let short = &VALUE[..3];
    assert_eq!(masked(&format!("id {short}"), "shop-api", VALUE), format!("id {short}"));
    assert_eq!(masked(&format!("x{head}y"), "shop-api", VALUE), format!("x{head}y"));
    assert_eq!(masked("", "shop-api", VALUE), "");
}

#[tokio::test]
async fn secret_run_is_a_changing_tool_refused_in_read_only_mode_and_while_a_plan_is_made() {
    use kagent_core::permission::{Decision, PermissionEngine, PermissionMode};
    let b = bench(false).await;
    let contract = b.run.contract();
    assert!(!contract.read_only && !contract.concurrency_safe);
    let call = b.run.assess(&json!({"command": "curl -H \"Authorization: $T\" https://example.com", "secret_env": {"T": "secret:shop-api"}}));
    assert!(!call.read_only && !call.concurrency_safe && !call.research);
    let engine = PermissionEngine::new(PermissionMode::ReadOnly, vec![]);
    assert!(matches!(engine.evaluate(&b.chat, "secret_run", &call), Decision::Deny { .. }));
    // The engine raises no card beside the tool's own, in no mode that runs changes.
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        engine.set_mode(mode);
        assert!(matches!(engine.evaluate(&b.chat, "secret_run", &call), Decision::Allow { .. }), "{mode:?}");
        engine.set_planning(&b.chat, true);
        assert!(matches!(engine.evaluate(&b.chat, "secret_run", &call), Decision::Deny { .. }), "{mode:?}");
        engine.set_planning(&b.chat, false);
    }
}
