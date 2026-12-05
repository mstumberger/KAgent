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
    // From voice in full: a sayable command may be confirmed by voice; an unsayable one is a card.
    let (card, ..) = run_from(&agent, &events, &chat, call("id -u"), Origin::Voice, Some((ApprovalDecision::Deny { reason: None }, ApprovalVia::Click))).await;
    assert!(card.unwrap().voice_ok);
    let (card, ..) = run_from(&agent, &events, &chat, call(cmd), Origin::Voice, Some((ApprovalDecision::Deny { reason: None }, ApprovalVia::Click))).await;
    assert!(!card.unwrap().voice_ok, "quotes and $: not said out loud");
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
