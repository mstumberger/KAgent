//! Fixture sessions for the review's tests, written by the tests into a temporary store (never the owner's sessions). `cf7e90a7` is
//! written after the table of section 2 of the plan (`plans/factory-flow.md`): the to-do, a subagent on a local model that failed, "I
//! said use Claude Code", four spoken approvals of the same coder start, the first of which failed, and Claude's report taken as a turn.

use std::path::Path;

use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::protocol::{Message, ToolCall, Via};
use kagent_core::session::last_turn::{LastStatus, LastTurn};
use kagent_core::session::{SessionMeta, SessionOrigin, SessionStore};
use serde_json::json;

pub const CF: &str = "cf7e90a7";

pub fn call(id: &str, name: &str, input: serde_json::Value) -> ToolCall {
    ToolCall { id: id.into(), name: name.into(), input }
}

pub fn owner(text: &str) -> Message {
    Message::user(text).with_via(Via::Voice)
}

/// Write a finished session of `origin` with `messages`; its last change is now.
pub async fn write(store: &SessionStore, id: &str, title: &str, origin: SessionOrigin, messages: &[Message]) -> SessionMeta {
    let now = chrono::Utc::now();
    let mut meta = SessionMeta::new(id.into(), title, origin, None, now);
    meta.message_count = messages.len();
    meta.last_turn = Some(LastTurn { turn_id: "t1".into(), status: LastStatus::Completed, error: None, class: None, model: "fake::test".into(), at: now, paused: false, by_owner: true, started_by: None });
    store.save_meta(&meta).await.unwrap();
    store.append(id, messages).await.unwrap();
    meta
}

/// The voice session of 2026-12-06, as the plan's table tells it.
pub async fn cf7e90a7(store: &SessionStore, audit: &Path) -> SessionMeta {
    let log = AuditLog::open(audit).unwrap();
    let coder = |id: &str| call(id, "coder_run", json!({"profile": "claude-plan", "project": "KAgent", "prompt": "find out what is new in KAgent"}));
    let summary = "start Claude Code (claude-plan) in KAgent";
    let mut m = vec![
        owner("Add this to to-do list: KAgent should tell me what is new in it."),
        Message::assistant("", vec![call("t1", "tickets", json!({"action": "add", "title": "What is new in KAgent"}))]),
    ];
    m.push(Message::tool_result(&call("t1", "tickets", json!({})), "Added IN-2 \"What is new in KAgent\" (todo, none) to the Inbox.", false));
    m.push(Message::assistant("Added it to your list.", vec![]));
    m.push(owner("Now work on it, find out what is new."));
    let a1 = call("a1", "agent_run", json!({"description": "research what is new for Mark", "model": "ollama::qwen3:8b"}));
    m.push(Message::assistant("", vec![a1.clone()]));
    m.push(Message::tool_result(&a1, "[Agent \"research what is new for Mark\" failed in 12 s]\nagent c1, profile general\nerror: the model did not answer", false));
    m.push(Message::assistant("The research did not finish.", vec![]));
    m.push(owner("I said use Claude Code."));
    // Four starts of the same coder, each asked out loud; the first ended in an error after its card.
    for (k, result, is_error) in [("k1", "the project KAgent is not known to the launcher", true), ("k2", "started agent c2", false), ("k3", "a run of claude-plan in KAgent is going on already", false), ("k4", "a run of claude-plan in KAgent is going on already", false)] {
        m.push(Message::assistant(if k == "k1" { "Starting Claude Code." } else { "" }, vec![coder(k)]));
        m.push(Message::tool_result(&coder(k), result, is_error));
        log.append(AuditKind::Approval, CF, json!({"requestId": format!("r-{k}"), "callId": k, "tool": "coder_run", "summary": summary, "reason": "", "decision": "allowOnce", "via": "voice"})).unwrap();
        log.append(AuditKind::ToolCall, CF, json!({"callId": k, "tool": "coder_run", "status": if is_error { "error" } else { "ok" }})).unwrap();
    }
    m.push(Message::assistant("Claude Code is working on it.", vec![]));
    // The plan came back as a report; the chat model took it as a turn of its own and ran mkdir.
    m.push(Message::user("[Agent \"find out what is new in KAgent\" done in 61 s]\nagent c2, profile claude-plan\n## Plan\n1. Generate docs/WHATS-NEW.md").with_via(Via::Agent));
    m.push(Message::assistant("", vec![call("p1", "shell", json!({"command": "mkdir -p docs/whats-new"}))]));
    m.push(Message::tool_result(&call("p1", "shell", json!({})), "", false));
    m.push(Message::assistant("Done.", vec![]));
    write(store, CF, "Voice 2026-12-06", SessionOrigin::Voice, &m).await
}

/// A session where nothing went wrong.
pub async fn clean(store: &SessionStore, id: &str) -> SessionMeta {
    let m = vec![Message::user("What is the disk usage?"), Message::assistant("Your disk is 41% full.", vec![])];
    write(store, id, "Disk", SessionOrigin::Chat, &m).await
}
