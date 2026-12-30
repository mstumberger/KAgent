//! The owner's comments on the diff of a journal change and of a ticket (diff.md section 10).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::http::StatusCode;
use chrono::Utc;
use kagent_core::agent::children::{ChildRequest, Profile};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::journal::{Change, ChangeJournal, ChangeStatus};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::comments::{change_note, send_change, send_ticket};
use crate::tickets::{By, Create, Tickets};

/// A model that writes down the user messages it is asked with, and answers at once, or (`hang`) never answers until the turn is cancelled.
#[derive(Clone, Default)]
struct Hang {
    hang: bool,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
}

#[async_trait]
impl ModelClient for Hang {
    async fn complete(&self, r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.seen.lock().unwrap().extend(r.messages.iter().filter(|m| m.role == kagent_core::protocol::Role::User).map(|m| m.content.clone()));
        if self.hang {
            cancel.cancelled().await;
            anyhow::bail!("cancelled")
        }
        Ok(ModelResponse { text: "noted".into(), ..Default::default() })
    }
}

fn body(path: &str, line: u32, side: &str, text: &str) -> Value {
    json!({"comments": [{"path": path, "line": line, "side": side, "text": text}]})
}

fn status<T: std::fmt::Debug>(r: Result<T, crate::server::HttpError>) -> (StatusCode, String) {
    let e = r.unwrap_err();
    (e.0, e.2)
}

async fn agent(model: Hang) -> (Arc<Agent>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let (events, _rx) = tokio::sync::broadcast::channel(16);
    let cfg = AgentConfig { model_ref: "fake::test".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(model),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store,
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    (agent, dir)
}

fn journal_with(dir: &std::path::Path, session: &str) -> (ChangeJournal, String) {
    let journal = ChangeJournal::new(dir.join("changes")).unwrap();
    let id = ChangeJournal::new_id();
    let change = Change { id: id.clone(), ts: Utc::now(), session_id: session.into(), call_id: "c".into(), tool: "write_file".into(), summary: "edit a.rs".into(), op: json!({"kind": "user"}), undo: None, privileged: false, status: ChangeStatus::Applied, before: None, after: None, undone_at: None, note: None };
    journal.save(&change).unwrap();
    (journal, id)
}

#[test]
fn the_note_of_a_change_has_the_owners_words_by_file_and_line_and_no_diff_text() {
    let dir = tempfile::tempdir().unwrap();
    let (journal, id) = journal_with(dir.path(), "sess-1");
    let b = json!({"comments": [{"path": "src/a.rs", "line": 12, "side": "new", "text": "rename   this"}, {"path": "src/b.rs", "line": 3, "side": "old", "text": "why removed?"}]});
    let (session, note, n) = change_note(&journal, &id, &b).unwrap();
    assert_eq!((session.as_str(), n), ("sess-1", 2));
    assert_eq!(note, format!("Review comments from the owner on one of your changes (the owner's own words, by file and line):\n{}\n- file \"src/a.rs\" line 12 (new) says: rename this\n- file \"src/b.rs\" line 3 (old) says: why removed?", crate::runs::comments::FILE_NAMES_NOTE));
    // A bad body is a 400 before the change is looked up; an unknown change is a 404.
    assert_eq!(status(change_note(&journal, "chg_nope", &json!({"comments": []}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(change_note(&journal, "chg_nope", &body("a", 1, "new", "x"))).0, StatusCode::NOT_FOUND);
    assert_eq!(status(change_note(&journal, "not-an-id", &body("a", 1, "new", "x"))).0, StatusCode::NOT_FOUND);
    assert_eq!(status(change_note(&journal, &id, &body("a", 1, "new", &"t".repeat(301)))).0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn comments_on_a_change_go_to_its_conversation_as_the_owners_message() {
    let model = Hang::default();
    let (agent, dir) = agent(model.clone()).await;
    let session = agent.store().create("chat").await.unwrap().id;
    let (journal, id) = journal_with(dir.path(), &session);
    let got = send_change(&agent, &journal, &id, &body("src/a.rs", 12, "new", "rename this")).await.unwrap();
    assert_eq!((got["via"].as_str(), got["state"].as_str(), got["comments"].as_u64()), (Some("conversation"), Some("started"), Some(1)), "{got}");
    // The model was asked with the owner's note as his message: the words by file and line, and nothing of the diff.
    let mut said = String::new();
    for _ in 0..60 {
        said = model.seen.lock().unwrap().join("\n");
        if said.contains("rename this") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(said.contains("Review comments from the owner on one of your changes") && said.contains("- file \"src/a.rs\" line 12 (new) says: rename this"), "{said}");
}

#[tokio::test]
async fn while_a_turn_runs_the_next_comments_wait_behind_it() {
    let (agent, dir) = agent(Hang { hang: true, ..Default::default() }).await;
    let session = agent.store().create("chat").await.unwrap().id;
    let (journal, id) = journal_with(dir.path(), &session);
    let got = send_change(&agent, &journal, &id, &body("src/a.rs", 12, "new", "rename this")).await.unwrap();
    assert_eq!(got["state"], "started", "{got}");
    let got = send_change(&agent, &journal, &id, &body("src/a.rs", 13, "new", "and this")).await.unwrap();
    assert_eq!((got["via"].as_str(), got["state"].as_str()), (Some("conversation"), Some("queued")), "{got}");
    agent.cancel(&session).await;
}

#[tokio::test]
async fn a_change_whose_conversation_is_gone_or_a_subagent_that_ended_is_refused_with_its_reason() {
    let (agent, dir) = agent(Hang { hang: true, ..Default::default() }).await;
    let (journal, id) = journal_with(dir.path(), "no-such-session");
    let (code, why) = status(send_change(&agent, &journal, &id, &body("a", 1, "new", "x")).await);
    assert!(code == StatusCode::NOT_FOUND && why.contains("no longer exists"), "{code} {why}");
    // A running subagent is told (steering); the same session after it ended is refused, not sent as a chat message.
    let parent = agent.store().create("parent").await.unwrap().id;
    let child = agent.start_child(ChildRequest { parent: parent.clone(), description: "d".into(), prompt: "go".into(), profile: Profile::general(), model: None, worker: false, no_digest: false, strong: None }).await.unwrap();
    let (journal, id) = journal_with(dir.path(), &child.id);
    let got = send_change(&agent, &journal, &id, &body("a", 1, "new", "x")).await.unwrap();
    assert_eq!(got["via"], "steering", "{got}");
    agent.cancel(&child.id).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (code, _) = status(send_change(&agent, &journal, &id, &body("a", 1, "new", "y")).await);
    assert_eq!(code, StatusCode::CONFLICT);
}

#[test]
fn comments_on_a_tickets_diff_become_one_note_of_the_owner() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = tokio::sync::broadcast::channel(16);
    let tickets = Tickets::new(dir.path().join("tickets"), tx);
    let t = tickets.create(Create { title: "Fix the thing".into(), ..Default::default() }, By::Owner).unwrap();
    let got = send_ticket(&tickets, &t.key, &json!({"comments": [{"path": "src/a.rs", "line": 4, "side": "new", "text": "use the helper"}, {"path": "src/b.rs", "line": 9, "side": "old", "text": "keep this"}]})).unwrap();
    assert_eq!((got["via"].as_str(), got["comments"].as_u64(), got["notes"].as_u64()), (Some("ticket"), Some(2), Some(1)), "{got}");
    let stored = tickets.list(&Default::default()).tickets.into_iter().find(|x| x.key == t.key).unwrap();
    assert_eq!(stored.notes.len(), 1);
    assert_eq!(stored.notes[0].by, By::Owner);
    assert_eq!(stored.notes[0].text, format!("Review comments from the owner on the changes of this ticket (the owner's own words, by file and line):\n{}\n- file \"src/a.rs\" line 4 (new) says: use the helper\n- file \"src/b.rs\" line 9 (old) says: keep this", crate::runs::comments::FILE_NAMES_NOTE));
    // A refused body stores nothing; an unknown ticket is a 404.
    assert_eq!(status(send_ticket(&tickets, &t.key, &json!({"comments": [{"path": "a", "line": 0, "side": "new", "text": "x"}]}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(send_ticket(&tickets, &t.key, &json!({"comments": [], "approve": true}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(status(send_ticket(&tickets, "NOPE-1", &body("a", 1, "new", "x"))).0, StatusCode::NOT_FOUND);
    let after = tickets.list(&Default::default()).tickets.into_iter().find(|x| x.key == t.key).unwrap();
    assert_eq!(after.notes.len(), 1, "nothing else was stored");
}
