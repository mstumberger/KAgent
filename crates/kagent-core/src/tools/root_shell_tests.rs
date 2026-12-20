//! The root shell (priv-ops.md section 7): the `shell` tool's `sudo` option through a FAKE
//! helper (a script of the test, never sudo), refused before any card while the owner's
//! switch is off, a card with the exact command when it is on, and the command sent as
//! one string.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::root_tests::{agent_with, run_from, FakeHelper};
use crate::permission::{ApprovalDecision, ApprovalVia, Decision, Origin, PermissionEngine, PermissionMode};
use crate::protocol::{ToolCall, ToolCallStatus};
use crate::tool::Tool;
use crate::tools::shell::{failure_note, sayable, Shell};

#[test]
fn the_card_says_root_the_exact_command_and_destruction() {
    let t = Shell::new();
    let a = t.assess(&json!({"command": "id -u", "sudo": true}));
    assert!(a.root_action && a.privileged && a.always_ask && !a.unsayable && a.summary == "as ROOT: id -u", "{a:?}");
    assert_eq!(a.timeout_ms, Some(130_000));
    assert!(t.assess(&json!({"command": "journalctl -u ssh | tail", "sudo": true})).unsayable, "a pipe is not said out loud");
    assert!(t.assess(&json!({"command": format!("echo {}", "a".repeat(120)), "sudo": true})).unsayable, "too long to say");
    assert!(!t.assess(&json!({"command": "ls -la", "sudo": false})).root_action, "without the option it is no root action");
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    let rm = t.assess(&json!({"command": "rm -rf /var/cache/old", "sudo": true}));
    assert_eq!(e.evaluate("s", "shell", &rm), Decision::Ask { reason: "runs as ROOT and looks destructive: it deletes files".into() });
    assert_eq!(e.evaluate("s", "shell", &t.assess(&json!({"command": "id", "sudo": true}))), Decision::Ask { reason: "runs as ROOT: check the exact command".into() });
    assert!(sayable("apt-get install -y htop") && !sayable("echo $HOME") && !sayable("a; b") && !sayable("cat x > y") && !sayable("ls *"));
    // `sudo` in the text, failing: the model is told about the option and the typed tools.
    assert!(failure_note("sudo apt-get update", false).unwrap().contains("`sudo: true` option"));
    assert!(failure_note("sudo apt-get update", true).is_none() && failure_note("ls /nope", false).is_none());
}

#[tokio::test]
async fn off_is_refused_before_any_card_and_on_runs_the_one_string() {
    let h = FakeHelper::new();
    let journal = tempfile::tempdir().unwrap();
    let services = h.services(journal.path(), Arc::new(Mutex::new(Vec::new())));
    let dir = tempfile::tempdir().unwrap();
    let (agent, events) = agent_with(dir.path(), PermissionMode::Full, vec![Arc::new(Shell::new())], Some(services));
    let chat = agent.store().create("chat").await.unwrap().id;
    let call = |cmd: &str| ToolCall { id: "c1".into(), name: "shell".into(), input: json!({"command": cmd, "sudo": true}) };
    let click = Some((ApprovalDecision::AllowOnce, ApprovalVia::Click));

    // Off: no card, the alternatives and where to switch it on.
    let (card, status, text) = run_from(&agent, &events, &chat, call("id -u"), Origin::Chat, click.clone()).await;
    assert!(card.is_none() && status == ToolCallStatus::Denied, "{text}");
    assert!(text.contains("the root shell is off") && text.contains("package (update, upgrade, install, remove), systemd, sysctl, kernel_module") && text.contains("Settings -> General -> Root"), "{text}");
    assert!(h.requests().iter().all(|r| r["op"] == "info"), "nothing but the question: {:?}", h.requests());

    // On (a new daemon: the answer is kept 30 s).
    h.answer("info.json", &json!({"ok": true, "op": "info", "info": {"api": 2, "version": "0.0.3", "ops": ["shell_root"], "rootShell": true}}));
    let services = h.services(journal.path(), Arc::new(Mutex::new(Vec::new())));
    let dir = tempfile::tempdir().unwrap();
    let (agent, events) = agent_with(dir.path(), PermissionMode::Full, vec![Arc::new(Shell::new())], Some(services.clone()));
    let chat = agent.store().create("chat").await.unwrap().id;
    let cmd = "id -u; echo \"$HOME\" 'quoted'";
    let (card, status, text) = run_from(&agent, &events, &chat, call(cmd), Origin::Chat, click.clone()).await;
    let card = card.expect("a card in full mode too");
    assert!(card.root_action && !card.can_remember && !card.voice_ok && card.preview.as_deref().unwrap().ends_with(cmd), "the exact command: {card:?}");
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    assert!(text.contains("uid=0(root)"));
    assert_eq!(h.requests().last().unwrap(), &json!({"op": "shell_root", "command": cmd}), "one string, nothing added");
    assert!(services.journal.list(5).iter().any(|c| c.privileged && c.tool == "shell" && c.op["command"] == cmd), "journaled as a root change");
    // From voice in full: any command may be confirmed by voice, an unsayable one by KAgent's summary (2026-12-16).
    let (card, ..) = run_from(&agent, &events, &chat, call("id -u"), Origin::Voice, Some((ApprovalDecision::Deny { reason: None }, ApprovalVia::Click))).await;
    assert!(card.unwrap().voice_ok);
    let (card, ..) = run_from(&agent, &events, &chat, call(cmd), Origin::Voice, Some((ApprovalDecision::Deny { reason: None }, ApprovalVia::Click))).await;
    assert!(card.unwrap().voice_ok, "quotes and $: said as KAgent's summary, the card shows the command");
    // Never from Telegram or an outside agent, on or not.
    for origin in [Origin::Telegram, Origin::Agent] {
        let (card, status, _) = run_from(&agent, &events, &chat, call("id -u"), origin, click.clone()).await;
        assert!(card.is_none() && status == ToolCallStatus::Denied);
    }
    // The owner removed the switch after the card: the helper's refusal says the same.
    h.answer("shell.json", &json!({"ok": false, "op": "shell_root", "code": "not_allowed", "message": "root shell disabled (owner creates /etc/kagent/allow-root-shell to enable)"}));
    let (_, status, text) = run_from(&agent, &events, &chat, call("id -u"), Origin::Chat, click.clone()).await;
    assert!(status == ToolCallStatus::Error && text.contains("Settings -> General -> Root"), "{text}");

    // An older helper (no `info`): reinstall.
    h.answer("info.json", &json!({"ok": false, "op": "info", "code": "invalid_input", "message": "unknown variant `info`"}));
    let services = h.services(journal.path(), Arc::new(Mutex::new(Vec::new())));
    let dir = tempfile::tempdir().unwrap();
    let (agent, events) = agent_with(dir.path(), PermissionMode::Ask, vec![Arc::new(Shell::new())], Some(services));
    let chat = agent.store().create("chat").await.unwrap().id;
    let (card, _, text) = run_from(&agent, &events, &chat, call("id -u"), Origin::Chat, click).await;
    assert!(card.is_none() && text.contains("older than this KAgent") && text.contains("reinstalls"), "{text}");
}

/// Security review F1 and the owner's decision of 2026-12-16: in a live session the model speaks the question; in `full` the
/// owner accepted that risk: the question is KAgent's sentence from the parsed command, its card shows the command, and his
/// spoken yes answers it, but only while the mode is `full`. Pipeline voice (a turn with `Via::Voice`) the same.
#[tokio::test]
async fn a_live_root_shell_card_takes_a_spoken_yes_in_full_only() {
    let h = FakeHelper::new();
    h.answer("info.json", &json!({"ok": true, "op": "info", "info": {"api": 2, "version": "0.0.3", "ops": ["shell_root"], "rootShell": true}}));
    let journal = tempfile::tempdir().unwrap();
    let services = h.services(journal.path(), Arc::new(Mutex::new(Vec::new())));
    let dir = tempfile::tempdir().unwrap();
    let (agent, events) = agent_with(dir.path(), PermissionMode::Full, vec![Arc::new(Shell::new())], Some(services));
    let s = agent.store().create("voice").await.unwrap().id;
    let call = ToolCall { id: "c1".into(), name: "shell".into(), input: json!({"command": "id -u", "sudo": true}) };
    let mut rx = events.subscribe();
    let (a, s2, c2) = (agent.clone(), s.clone(), call.clone());
    let running = tokio::spawn(async move { a.execute_call(&s2, "live", &c2, &tokio_util::sync::CancellationToken::new(), crate::tool::PrivilegeMethod::None).await });
    let card = loop {
        if let Ok(crate::protocol::AgentEvent::ApprovalRequested(r)) = rx.recv().await {
            break r;
        }
    };
    assert!(card.root_action && card.voice_ok, "the live model's root command in full: a spoken yes");
    assert!(!agent.broker().resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Voice), "not without the mode of the moment");
    assert!(!agent.broker().resolve_spoken(&card.request_id, ApprovalDecision::AllowOnce, false), "the mode left full: a click");
    assert!(agent.broker().resolve(&card.request_id, ApprovalDecision::Deny { reason: None }, ApprovalVia::Click));
    assert_eq!(running.await.unwrap().1, ToolCallStatus::Denied);
    // The same command in a Brain turn of voice: KAgent's own voice reads the card, so it may be confirmed by voice.
    let (card, ..) = run_from(&agent, &events, &s, call, Origin::Voice, Some((ApprovalDecision::Deny { reason: None }, ApprovalVia::Click))).await;
    assert!(card.unwrap().voice_ok);
}

/// Security review F3: a root command with a hidden or direction-changing character is refused before any card and in
/// the call itself; the helper is never asked to run it.
#[tokio::test]
async fn hidden_characters_are_refused_before_any_card_and_in_the_call() {
    let h = FakeHelper::new();
    h.answer("info.json", &json!({"ok": true, "op": "info", "info": {"api": 2, "version": "0.0.3", "ops": ["shell_root"], "rootShell": true}}));
    let journal = tempfile::tempdir().unwrap();
    let services = h.services(journal.path(), Arc::new(Mutex::new(Vec::new())));
    let dir = tempfile::tempdir().unwrap();
    let (agent, events) = agent_with(dir.path(), PermissionMode::Full, vec![Arc::new(Shell::new())], Some(services.clone()));
    let chat = agent.store().create("chat").await.unwrap().id;
    for cmd in ["ls\rrm -rf /", "id\n-u", "ls\t-la", "ls \u{1b}[2K", "echo \u{202e}fdp", "rm\u{200b} x", "a\u{2066}b"] {
        let call = ToolCall { id: "c1".into(), name: "shell".into(), input: json!({"command": cmd, "sudo": true}) };
        let (card, status, text) = run_from(&agent, &events, &chat, call, Origin::Chat, Some((ApprovalDecision::AllowOnce, ApprovalVia::Click))).await;
        assert!(card.is_none() && status == ToolCallStatus::Denied && text.contains("hidden or direction-changing"), "{cmd:?}: {text}");
    }
    // The call itself refuses too, whoever reaches it.
    let out = Shell::new().call(json!({"command": "id\u{202e}", "sudo": true}), super::root_tests::ctx(services)).await.unwrap();
    assert!(out.is_error && out.content.contains("hidden or direction-changing"));
    assert!(h.requests().iter().all(|r| r["op"] != "shell_root"), "nothing reached shell_root");
}
